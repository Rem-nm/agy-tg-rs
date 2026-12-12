use anyhow::Result;
use chrono::Utc;
use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

use crate::telegram::client::TelegramClient;
use crate::telegram::types::Message;

/// Resolve incoming Telegram message (text, photo, document, sticker, reply context)
/// into a prompt string ready for `agy`.
pub async fn resolve_incoming_prompt(
    tg: &TelegramClient,
    temp_dir: &Path,
    msg: &Message,
) -> Result<Option<String>> {
    let chat_dir = temp_dir.join(format!("chat_{}", msg.chat.id));
    let mut parts: Vec<String> = Vec::new();

    // Include reply-to quote context if present
    if let Some(ref reply) = msg.reply_to_message {
        let rtext = reply
            .text
            .as_deref()
            .or(reply.caption.as_deref())
            .unwrap_or("")
            .trim();
        if !rtext.is_empty() {
            let preview: String = rtext.chars().take(500).collect();
            parts.push(format!("[引用消息]: {preview}"));
        }
    }

    // Handle photo (pick highest resolution)
    if let Some(ref photos) = msg.photo {
        if let Some(best) = photos.last() {
            let ts = Utc::now().timestamp_millis();
            let suffix: String = best.file_id.chars().rev().take(8).collect();
            let dest = chat_dir.join(format!("photo_{ts}_{suffix}.jpg"));
            if tg.download_file(&best.file_id, &dest).await.is_ok() {
                parts.push(format!("Please analyze this image: {}", dest.display()));
            }
        }
    }

    // Handle document
    if let Some(ref doc) = msg.document {
        let safe_name = doc
            .file_name
            .as_deref()
            .unwrap_or("attachment.bin")
            .replace(['/', '\\', '\0'], "_");
        let ts = Utc::now().timestamp_millis();
        let dest = chat_dir.join(format!("doc_{ts}_{safe_name}"));
        if tg.download_file(&doc.file_id, &dest).await.is_ok() {
            parts.push(format!("Attached file saved at: {}", dest.display()));
        }
    }

    // Handle Telegram Sticker (custom feature preserved from agy-telegram!)
    if let Some(ref sticker) = msg.sticker {
        let emoji = sticker.emoji.as_deref().unwrap_or("🙂");
        let pack = sticker.set_name.as_deref().unwrap_or("unknown");
        let kind = if sticker.is_animated {
            "Animated"
        } else if sticker.is_video {
            "Video"
        } else {
            "Static"
        };
        let mut line = format!("[Telegram Sticker | Emoji: {emoji} | Pack: {pack} | Type: {kind}]");
        // For static stickers or thumbnails, download so vision model can inspect it if desired
        let dl_id = if !sticker.is_animated && !sticker.is_video {
            Some((sticker.file_id.as_str(), "webp"))
        } else {
            sticker
                .thumbnail
                .as_ref()
                .map(|t| (t.file_id.as_str(), "jpg"))
        };
        if let Some((fid, ext)) = dl_id {
            let ts = Utc::now().timestamp_millis();
            let dest = chat_dir.join(format!("sticker_{ts}.{ext}"));
            if tg.download_file(fid, &dest).await.is_ok() {
                line.push_str(&format!("\nSticker image file: {}", dest.display()));
            }
        }
        parts.push(line);
    }

    // Main text or media caption
    if let Some(text) = msg.text.as_deref().or(msg.caption.as_deref()) {
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            parts.push(trimmed.to_string());
        }
    }

    if parts.is_empty() {
        Ok(None)
    } else {
        Ok(Some(parts.join("\n\n")))
    }
}

fn image_path_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r#"(?:file://)?(/(?:[^\s\)\]`"']+?)\.(?:png|jpg|jpeg|webp|gif))"#)
            .expect("valid image regex")
    })
}

/// Detect existing local image paths referenced in AGY's reply text so we can auto-send them as Telegram photos,
/// excluding any user-uploaded files residing inside `exclude_dir` (`bot.temp_dir`).
pub fn extract_existing_image_paths(
    text: &str,
    exclude_dir: &Path,
    max_count: usize,
) -> Vec<PathBuf> {
    let canonical_exclude = std::fs::canonicalize(exclude_dir).ok();
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for cap in image_path_re().captures_iter(text) {
        if let Some(m) = cap.get(1) {
            let p = PathBuf::from(m.as_str());
            if p.starts_with(exclude_dir) {
                continue;
            }
            if !p.is_file() {
                continue;
            }
            if let (Some(ref ex_canon), Ok(p_canon)) = (&canonical_exclude, std::fs::canonicalize(&p)) {
                if p_canon.starts_with(ex_canon) {
                    continue;
                }
            }
            if seen.insert(p.clone()) {
                found.push(p);
                if found.len() >= max_count {
                    break;
                }
            }
        }
    }
    found
}

/// Recursively remove downloaded media files in `temp_dir` older than `max_age`.
pub async fn cleanup_stale_temp_files(temp_dir: &Path, max_age: Duration) -> usize {
    let dir = temp_dir.to_path_buf();
    tokio::task::spawn_blocking(move || cleanup_dir_blocking(&dir, max_age, true))
        .await
        .unwrap_or(0)
}

fn cleanup_dir_blocking(dir: &Path, max_age: Duration, is_root: bool) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let now = SystemTime::now();
    let mut removed = 0usize;
    let mut remaining = 0usize;

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            removed += cleanup_dir_blocking(&path, max_age, false);
            if path.exists() {
                remaining += 1;
            }
        } else if path.is_file() {
            let expired = entry
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|mt| now.duration_since(mt).ok())
                .map(|age| age >= max_age)
                .unwrap_or(false);
            if expired && std::fs::remove_file(&path).is_ok() {
                removed += 1;
            } else {
                remaining += 1;
            }
        }
    }

    if !is_root && remaining == 0 {
        let _ = std::fs::remove_dir(dir);
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn excludes_temp_dir_images_and_cleans_stale_files() {
        let base = std::env::temp_dir().join(format!("agy-tg-rs-media-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let temp_dir = base.join("temp");
        let chat_dir = temp_dir.join("chat_1");
        let out_dir = base.join("generated");
        std::fs::create_dir_all(&chat_dir).unwrap();
        std::fs::create_dir_all(&out_dir).unwrap();

        let uploaded = chat_dir.join("photo_1.jpg");
        let generated = out_dir.join("result.png");
        std::fs::write(&uploaded, b"in").unwrap();
        std::fs::write(&generated, b"out").unwrap();

        let reply = format!(
            "Analyzed {} and generated {}",
            uploaded.display(),
            generated.display()
        );
        let found = extract_existing_image_paths(&reply, &temp_dir, 4);
        assert_eq!(found, vec![generated]);

        let removed = cleanup_stale_temp_files(&temp_dir, Duration::ZERO).await;
        assert_eq!(removed, 1);
        assert!(!uploaded.exists());
        assert!(!chat_dir.exists());

        let _ = std::fs::remove_dir_all(&base);
    }
}
