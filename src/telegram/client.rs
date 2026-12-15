use anyhow::{anyhow, Context, Result};
use reqwest::multipart;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

use crate::telegram::types::{
    ApiResponse, BotCommand, Message, ReactionTypeEmoji, ReplyMarkup, TgFile, Update, User,
};

const MAX_DOWNLOAD_BYTES: u64 = 20 * 1024 * 1024;

fn check_download_size(size: u64, limit: u64) -> Result<()> {
    if size > limit {
        anyhow::bail!("attachment exceeds download limit of {limit} bytes");
    }
    Ok(())
}

// Keep cleanup armed across awaits, including cancellation by /stop.
struct PartialDownload(Option<PathBuf>);

impl Drop for PartialDownload {
    fn drop(&mut self) {
        if let Some(path) = self.0.take() {
            if let Err(e) = std::fs::remove_file(path) {
                tracing::warn!(error = %e, "failed to remove partial download");
            }
        }
    }
}

fn create_download(path: PathBuf) -> std::io::Result<(PartialDownload, tokio::fs::File)> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(&path)?;
    Ok((PartialDownload(Some(path)), tokio::fs::File::from_std(file)))
}

#[derive(Clone)]
pub struct TelegramClient {
    token: String,
    http: reqwest::Client,
    poll_http: reqwest::Client,
    #[cfg(test)]
    test_server: Option<std::net::SocketAddr>,
}

impl TelegramClient {
    pub fn new(token: String) -> Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(25))
            .pool_idle_timeout(Duration::from_secs(60))
            .build()
            .context("failed to build reqwest client")?;

        let poll_http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(40))
            .pool_idle_timeout(Duration::from_secs(60))
            .build()
            .context("failed to build reqwest poll client")?;

        Ok(Self {
            token,
            http,
            poll_http,
            #[cfg(test)]
            test_server: None,
        })
    }

    #[cfg(test)]
    pub(crate) fn for_test(server: std::net::SocketAddr) -> Self {
        let http = reqwest::Client::builder().no_proxy().build().unwrap();
        Self {
            token: String::new(),
            poll_http: http.clone(),
            http,
            test_server: Some(server),
        }
    }

    fn api_url(&self, method: &str) -> String {
        #[cfg(test)]
        if let Some(server) = self.test_server {
            return format!("http://{server}/{method}");
        }
        format!("https://api.telegram.org/bot{}/{}", self.token, method)
    }

    fn file_url(&self, file_path: &str) -> String {
        format!("https://api.telegram.org/file/bot{}/{}", self.token, file_path)
    }

    async fn call_json<T: DeserializeOwned>(&self, method: &str, body: &Value) -> Result<T> {
        let url = self.api_url(method);
        let mut last_err = None;
        for attempt in 1..=3u32 {
            match self.http.post(&url).json(body).send().await {
                Ok(resp) => {
                    let status = resp.status();
                    let text = resp.text().await.unwrap_or_default();
                    if let Ok(parsed) = serde_json::from_str::<ApiResponse<T>>(&text) {
                        if parsed.ok {
                            if let Some(res) = parsed.result {
                                return Ok(res);
                            }
                        }
                        let desc = self.redact_token(&parsed.description.unwrap_or_else(|| text.clone()));
                        // Do not retry 4xx Telegram API logic errors (except 429)
                        if parsed.error_code == Some(429) && attempt < 3 {
                            tokio::time::sleep(Duration::from_secs(2 * attempt as u64)).await;
                            continue;
                        }
                        return Err(anyhow!(
                            "Telegram API {} failed (HTTP {}): {}",
                            method,
                            status,
                            desc
                        ));
                    }
                    last_err = Some(anyhow!(
                        "Telegram API {} non-JSON response (HTTP {}): {}",
                        method,
                        status,
                        self.redact_token(&truncate_chars(&text, 200))
                    ));
                }
                Err(e) => {
                    last_err = Some(self.sanitize_reqwest_err(&format!("Telegram API {method} network error"), e));
                }
            }
            if attempt < 3 {
                tokio::time::sleep(Duration::from_millis(600 * attempt as u64)).await;
            }
        }
        Err(last_err.unwrap_or_else(|| anyhow!("Telegram API {} failed", method)))
    }

    pub async fn get_me(&self) -> Result<User> {
        self.call_json("getMe", &json!({})).await
    }

    pub async fn get_updates(
        &self,
        offset: i64,
        limit: usize,
        timeout_secs: u64,
    ) -> Result<Vec<Update>> {
        let url = self.api_url("getUpdates");
        let body = json!({
            "offset": offset,
            "limit": limit,
            "timeout": timeout_secs,
            "allowed_updates": ["message", "callback_query"]
        });
        let resp = self
            .poll_http
            .post(&url)
            .json(&body)
            .send()
            .await
            .map_err(|e| self.sanitize_reqwest_err("getUpdates network error", e))?;
        let text = resp
            .text()
            .await
            .map_err(|e| self.sanitize_reqwest_err("getUpdates read body failed", e))?;
        let parsed: ApiResponse<Vec<Update>> =
            serde_json::from_str(&text).context("getUpdates JSON parse failed")?;
        if parsed.ok {
            Ok(parsed.result.unwrap_or_default())
        } else {
            Err(anyhow!(
                "getUpdates error: {}",
                self.redact_token(&parsed.description.unwrap_or_default())
            ))
        }
    }

    pub async fn set_my_commands(&self, commands: &[BotCommand]) -> Result<()> {
        let _: bool = self
            .call_json("setMyCommands", &json!({ "commands": commands }))
            .await?;
        Ok(())
    }

    pub async fn send_chat_action(&self, chat_id: i64, action: &str) {
        let _: Result<bool> = self
            .call_json(
                "sendChatAction",
                &json!({ "chat_id": chat_id, "action": action }),
            )
            .await;
    }

    pub async fn set_message_reaction(
        &self,
        chat_id: i64,
        message_id: i64,
        emoji: Option<&str>,
    ) {
        let reaction: Vec<ReactionTypeEmoji> = emoji
            .map(|e| {
                vec![ReactionTypeEmoji {
                    kind: "emoji",
                    emoji: e.to_string(),
                }]
            })
            .unwrap_or_default();
        let res: Result<bool> = self
            .call_json(
                "setMessageReaction",
                &json!({
                    "chat_id": chat_id,
                    "message_id": message_id,
                    "reaction": reaction,
                    "is_big": false
                }),
            )
            .await;
        if let Err(e) = res {
            tracing::debug!("setMessageReaction ignored error: {e}");
        }
    }

    pub async fn send_message(
        &self,
        chat_id: i64,
        text: &str,
        html: bool,
        reply_to_message_id: Option<i64>,
        reply_markup: Option<&ReplyMarkup>,
    ) -> Result<Message> {
        let mut body = json!({
            "chat_id": chat_id,
            "text": text,
            "disable_web_page_preview": true
        });
        if html {
            body["parse_mode"] = json!("HTML");
        }
        if let Some(rid) = reply_to_message_id {
            body["reply_parameters"] = json!({
                "message_id": rid,
                "allow_sending_without_reply": true
            });
        }
        if let Some(markup) = reply_markup {
            body["reply_markup"] = serde_json::to_value(markup)?;
        }

        match self.call_json::<Message>("sendMessage", &body).await {
            Ok(msg) => Ok(msg),
            Err(e) if html && e.to_string().contains("parse entities") => {
                tracing::warn!("HTML parse failed in sendMessage, falling back to plain text: {e}");
                let mut plain_body = body;
                if let Some(obj) = plain_body.as_object_mut() {
                    obj.remove("parse_mode");
                    obj.insert("text".to_string(), json!(strip_html_tags(text)));
                }
                self.call_json("sendMessage", &plain_body).await
            }
            Err(e) => Err(e),
        }
    }

    pub async fn edit_message_text(
        &self,
        chat_id: i64,
        message_id: i64,
        text: &str,
        html: bool,
        reply_markup: Option<&ReplyMarkup>,
    ) -> Result<()> {
        let mut body = json!({
            "chat_id": chat_id,
            "message_id": message_id,
            "text": text,
            "disable_web_page_preview": true
        });
        if html {
            body["parse_mode"] = json!("HTML");
        }
        if let Some(markup) = reply_markup {
            body["reply_markup"] = serde_json::to_value(markup)?;
        }

        match self.call_json::<Value>("editMessageText", &body).await {
            Ok(_) => Ok(()),
            Err(e) if e.to_string().contains("message is not modified") => Ok(()),
            Err(e) if html && e.to_string().contains("parse entities") => {
                let mut plain_body = body;
                if let Some(obj) = plain_body.as_object_mut() {
                    obj.remove("parse_mode");
                    obj.insert("text".to_string(), json!(strip_html_tags(text)));
                }
                let _ = self.call_json::<Value>("editMessageText", &plain_body).await;
                Ok(())
            }
            Err(e) => Err(e),
        }
    }

    pub async fn delete_message(&self, chat_id: i64, message_id: i64) {
        let _: Result<bool> = self
            .call_json(
                "deleteMessage",
                &json!({ "chat_id": chat_id, "message_id": message_id }),
            )
            .await;
    }

    pub async fn answer_callback_query(&self, callback_query_id: &str, text: Option<&str>) {
        let mut body = json!({ "callback_query_id": callback_query_id });
        if let Some(t) = text {
            body["text"] = json!(t);
        }
        let _: Result<bool> = self.call_json("answerCallbackQuery", &body).await;
    }

    pub async fn send_photo(
        &self,
        chat_id: i64,
        file_path: &Path,
        caption: Option<&str>,
    ) -> Result<Message> {
        let bytes = tokio::fs::read(file_path)
            .await
            .with_context(|| format!("failed reading photo {}", file_path.display()))?;
        let filename = file_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("image.png")
            .to_string();
        let part = multipart::Part::bytes(bytes).file_name(filename);
        let mut form = multipart::Form::new()
            .text("chat_id", chat_id.to_string())
            .part("photo", part);
        if let Some(cap) = caption {
            form = form.text("caption", cap.to_string());
        }

        let resp = self
            .http
            .post(self.api_url("sendPhoto"))
            .multipart(form)
            .send()
            .await
            .map_err(|e| self.sanitize_reqwest_err("sendPhoto request failed", e))?;
        let text = resp
            .text()
            .await
            .map_err(|e| self.sanitize_reqwest_err("sendPhoto read body failed", e))?;
        let parsed: ApiResponse<Message> = serde_json::from_str(&text)?;
        if parsed.ok {
            parsed.result.ok_or_else(|| anyhow!("sendPhoto empty result"))
        } else {
            Err(anyhow!(
                "sendPhoto failed: {}",
                parsed.description.unwrap_or_default()
            ))
        }
    }

    pub async fn download_file(&self, file_id: &str, dest_path: &Path) -> Result<()> {
        let info: TgFile = self
            .call_json("getFile", &json!({ "file_id": file_id }))
            .await?;
        if let Some(size) = info.file_size {
            check_download_size(size, MAX_DOWNLOAD_BYTES)?;
        }
        let fp = info
            .file_path
            .ok_or_else(|| anyhow!("getFile returned empty file_path"))?;
        let resp = self
            .http
            .get(self.file_url(&fp))
            .send()
            .await
            .map_err(|e| self.sanitize_reqwest_err("file download failed", e))?;
        self.save_download(resp, dest_path, MAX_DOWNLOAD_BYTES)
            .await
    }

    async fn save_download(
        &self,
        mut resp: reqwest::Response,
        dest_path: &Path,
        limit: u64,
    ) -> Result<()> {
        if !resp.status().is_success() {
            return Err(anyhow!("file download failed (HTTP {})", resp.status()));
        }
        if let Some(size) = resp.content_length() {
            check_download_size(size, limit)?;
        }
        let path = dest_path.to_owned();
        let (mut partial, mut file) =
            tokio::task::spawn_blocking(move || create_download(path)).await??;
        let mut received = 0u64;
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| self.sanitize_reqwest_err("file download read body failed", e))?
        {
            received = received.saturating_add(chunk.len() as u64);
            check_download_size(received, limit)?;
            file.write_all(&chunk).await?;
        }
        file.flush().await?;
        partial.0 = None;
        Ok(())
    }

    fn sanitize_reqwest_err(&self, op: &str, err: reqwest::Error) -> anyhow::Error {
        let cleaned = err.without_url().to_string();
        anyhow!("{op}: {}", self.redact_token(&cleaned))
    }

    fn redact_token(&self, text: &str) -> String {
        if self.token.is_empty() {
            text.to_string()
        } else {
            text.replace(&self.token, "<REDACTED>")
        }
    }
}

fn truncate_chars(input: &str, max_chars: usize) -> String {
    input.chars().take(max_chars).collect()
}

fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '<' {
            // Only strip well-formed tags `<...>` that close before another `<`.
            if let Some(rel_end) = chars[i + 1..].iter().position(|&c| c == '>' || c == '<') {
                if chars[i + 1 + rel_end] == '>' {
                    i += rel_end + 2;
                    continue;
                }
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn response(payload: &'static str) -> reqwest::Response {
        use tokio::io::AsyncReadExt;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0; 1024];
            let _ = socket.read(&mut buf).await.unwrap();
            socket.write_all(payload.as_bytes()).await.unwrap();
        });
        reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap()
            .get(format!("http://{addr}/"))
            .send()
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn limits_streamed_downloads_and_preserves_existing_files() {
        let dir = std::env::temp_dir().join(format!("agy-download-{}", std::process::id()));
        let path = dir.join("attachment");
        let client = TelegramClient::new("test".into()).unwrap();
        let oversized = "HTTP/1.1 200 OK\r\nContent-Length: 5\r\n\r\nabcde";
        let chunked =
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n";
        for payload in [oversized, chunked] {
            let err = client
                .save_download(response(payload).await, &path, 4)
                .await
                .unwrap_err();
            assert!(err.to_string().contains("exceeds download limit"));
            assert!(!path.exists());
        }
        let truncated = "HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nabc";
        assert!(client
            .save_download(response(truncated).await, &path, 4)
            .await
            .is_err());
        assert!(!path.exists());

        let (guard, file) = create_download(path.clone()).unwrap();
        drop(file);
        drop(guard);
        assert!(!path.exists());

        client
            .save_download(response(chunked).await, &path, 5)
            .await
            .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
        let other = "HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nxyz";
        assert!(client
            .save_download(response(other).await, &path, 5)
            .await
            .is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"abcde");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn truncates_utf8_without_panicking_and_redacts_token() {
        let cn = "中文网关错误页面".repeat(40);
        let truncated = truncate_chars(&cn, 200);
        assert_eq!(truncated.chars().count(), 200);

        let client = TelegramClient::new("123456:SECRET_TOKEN_XYZ".to_string()).unwrap();
        let redacted = client.redact_token("error for https://api.telegram.org/bot123456:SECRET_TOKEN_XYZ/getMe");
        assert!(!redacted.contains("SECRET_TOKEN_XYZ"));
        assert!(redacted.contains("<REDACTED>"));

        let stripped = strip_html_tags("<b>Hi</b> a < b &amp; c");
        assert_eq!(stripped, "Hi a < b & c");
    }
}
