use anyhow::{anyhow, Context, Result};
use reqwest::multipart;
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

use crate::telegram::types::{
    ApiResponse, BotCommand, Message, ReactionTypeEmoji, ReplyMarkup, TgFile, Update, User,
};

#[derive(Clone)]
pub struct TelegramClient {
    token: String,
    http: reqwest::Client,
    poll_http: reqwest::Client,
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
        })
    }

    fn api_url(&self, method: &str) -> String {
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

    pub async fn get_updates(&self, offset: i64, timeout_secs: u64) -> Result<Vec<Update>> {
        let url = self.api_url("getUpdates");
        let body = json!({
            "offset": offset,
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
        let fp = info
            .file_path
            .ok_or_else(|| anyhow!("getFile returned empty file_path"))?;
        let resp = self
            .http
            .get(self.file_url(&fp))
            .send()
            .await
            .map_err(|e| self.sanitize_reqwest_err("file download failed", e))?;
        if !resp.status().is_success() {
            return Err(anyhow!("file download failed (HTTP {})", resp.status()));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| self.sanitize_reqwest_err("file download read body failed", e))?;
        if let Some(parent) = dest_path.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(dest_path, &bytes).await?;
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
