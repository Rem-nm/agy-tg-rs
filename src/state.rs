use anyhow::{Context, Result};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tokio::sync::{Mutex, RwLock};

use crate::config::BotConfig;
use crate::i18n::Lang;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BotStateFile {
    pub update_offset: i64,
    pub sessions: HashMap<String, ChatSession>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChatSession {
    pub conversation_id: Option<String>,
    pub conversation_title: Option<String>,
    pub conversation_step_count: Option<u64>,
    pub settings: SessionSettings,
    pub last_run: Option<LastRunStats>,
    pub usage_totals: UsageTotals,
    pub context_tokens: Option<String>,
    pub context_percentage: Option<u8>,
    pub active_input_tokens: Option<u64>,
    pub updated_at: Option<String>,
    pub last_menu_message_id: Option<i64>,
    pub session_epoch: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionSettings {
    pub model: String,
    pub effort: String,
    pub mode: String,
    pub sandbox: bool,
    pub workspace: Option<String>,
    pub add_dirs: Vec<String>,
    /// Optional per-chat runtime override: `Some(true)` = 极简模式(聊天), `Some(false)` = 正常模式,
    /// `None` = inherit Bot/Profile defaults.
    pub minimal_mode: Option<bool>,
    /// Optional explicit Markdown memory file path bound to this chat session.
    pub memory_file: Option<String>,
    /// When true, explicitly disables conversation-profile memory for this chat without deleting files.
    pub memory_disabled: bool,
    /// Optional per-chat language override (`zh` / `en` / `ja` / `ko`).
    pub language: Option<Lang>,
}

impl Default for SessionSettings {
    fn default() -> Self {
        Self {
            model: "gemini-4-neon-medium".to_string(),
            effort: "medium".to_string(),
            mode: "accept-edits".to_string(),
            sandbox: false,
            workspace: None,
            add_dirs: Vec::new(),
            minimal_mode: None,
            memory_file: None,
            memory_disabled: false,
            language: None,
        }
    }
}

impl SessionSettings {
    pub fn from_bot_config(bot: &BotConfig) -> Self {
        Self {
            model: bot.default_model.clone(),
            effort: bot.default_effort.clone(),
            mode: bot.default_mode.clone(),
            sandbox: bot.default_sandbox,
            workspace: None,
            add_dirs: Vec::new(),
            minimal_mode: None,
            memory_file: None,
            memory_disabled: false,
            language: None,
        }
    }
}

impl ChatSession {
    pub fn effective_lang(&self, bot: &BotConfig) -> Lang {
        self.settings.language.unwrap_or(bot.language)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UsageTotals {
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
    #[serde(default)]
    pub thinking_tokens: u64,
    #[serde(default)]
    pub cache_read_tokens: u64,
    #[serde(default)]
    pub total_tokens: u64,
}

impl UsageTotals {
    pub fn add(&mut self, other: &UsageTotals) {
        self.input_tokens = self.input_tokens.saturating_add(other.input_tokens);
        self.output_tokens = self.output_tokens.saturating_add(other.output_tokens);
        self.thinking_tokens = self.thinking_tokens.saturating_add(other.thinking_tokens);
        self.cache_read_tokens = self.cache_read_tokens.saturating_add(other.cache_read_tokens);
        self.total_tokens = self.total_tokens.saturating_add(other.total_tokens);
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LastRunStats {
    pub model: Option<String>,
    pub usage: Option<UsageTotals>,
    pub duration_ms: Option<u64>,
    pub num_turns: Option<u64>,
    pub tool_calls: u64,
    pub status: Option<String>,
    pub completed_at: Option<String>,
}

pub struct StateStore {
    path: PathBuf,
    inner: RwLock<BotStateFile>,
    persist_lock: Mutex<()>,
}

impl StateStore {
    pub fn load(path: &Path) -> Result<Self> {
        let state = if path.exists() {
            let raw = std::fs::read_to_string(path)
                .with_context(|| format!("failed reading state file {}", path.display()))?;
            match serde_json::from_str::<BotStateFile>(&raw) {
                Ok(parsed) => parsed,
                Err(e) => {
                    let ts = Utc::now().timestamp();
                    let backup_name = format!(
                        "{}.corrupt.{ts}",
                        path.file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("state.json")
                    );
                    let backup_path = path.with_file_name(backup_name);
                    match std::fs::rename(path, &backup_path) {
                        Ok(()) => {
                            tracing::warn!(
                                path = %path.display(),
                                backup = %backup_path.display(),
                                error = %e,
                                "state file malformed; preserved corrupt backup and starting fresh"
                            );
                        }
                        Err(re) => {
                            tracing::warn!(
                                path = %path.display(),
                                error = %e,
                                rename_error = %re,
                                "state file malformed and backup rename failed; starting fresh"
                            );
                        }
                    }
                    BotStateFile::default()
                }
            }
        } else {
            BotStateFile::default()
        };

        Ok(Self {
            path: path.to_path_buf(),
            inner: RwLock::new(state),
            persist_lock: Mutex::new(()),
        })
    }

    pub async fn update_offset(&self) -> i64 {
        self.inner.read().await.update_offset
    }

    pub async fn set_update_offset(&self, offset: i64) -> Result<()> {
        let _persist_guard = self.persist_lock.lock().await;
        let mut snapshot = self.inner.read().await.clone();
        if offset <= snapshot.update_offset {
            return Ok(());
        }
        snapshot.update_offset = offset;
        // Keep the in-memory checkpoint consistent with the last successful write.
        self.write_snapshot(&snapshot).await?;
        self.inner.write().await.update_offset = offset;
        Ok(())
    }

    pub async fn get_or_init_session(&self, chat_id: i64, bot: &BotConfig) -> ChatSession {
        let key = chat_id.to_string();
        let guard = self.inner.read().await;
        if let Some(existing) = guard.sessions.get(&key) {
            let mut s = existing.clone();
            if let Some(pinned) = &bot.pinned_conversation_id {
                s.conversation_id = Some(pinned.clone());
            }
            return s;
        }
        drop(guard);

        let mut guard = self.inner.write().await;
        let entry = guard.sessions.entry(key).or_insert_with(|| ChatSession {
            conversation_id: bot.pinned_conversation_id.clone(),
            settings: SessionSettings::from_bot_config(bot),
            updated_at: Some(Utc::now().to_rfc3339()),
            ..Default::default()
        });
        let mut s = entry.clone();
        if let Some(pinned) = &bot.pinned_conversation_id {
            s.conversation_id = Some(pinned.clone());
        }
        s
    }

    pub async fn mutate_session<F>(&self, chat_id: i64, bot: &BotConfig, f: F) -> Result<ChatSession>
    where
        F: FnOnce(&mut ChatSession),
    {
        let key = chat_id.to_string();
        let updated = {
            let mut guard = self.inner.write().await;
            let entry = guard.sessions.entry(key).or_insert_with(|| ChatSession {
                conversation_id: bot.pinned_conversation_id.clone(),
                settings: SessionSettings::from_bot_config(bot),
                ..Default::default()
            });
            f(entry);
            if let Some(pinned) = &bot.pinned_conversation_id {
                entry.conversation_id = Some(pinned.clone());
            }
            entry.updated_at = Some(Utc::now().to_rfc3339());
            entry.clone()
        };
        self.persist().await?;
        Ok(updated)
    }

    pub async fn persist(&self) -> Result<()> {
        let _persist_guard = self.persist_lock.lock().await;
        let snapshot = self.inner.read().await.clone();
        self.write_snapshot(&snapshot).await
    }

    pub fn pending_path(&self) -> PathBuf {
        let mut path = self.path.as_os_str().to_owned();
        path.push(".pending");
        path.into()
    }

    async fn write_snapshot(&self, snapshot: &BotStateFile) -> Result<()> {
        write_atomic(&self.path, &serde_json::to_vec_pretty(snapshot)?).await
    }
}

pub(crate) async fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    use tokio::io::AsyncWriteExt;
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    {
        let mut opts = tokio::fs::OpenOptions::new();
        opts.create(true).write(true).truncate(true);
        #[cfg(unix)]
        opts.mode(0o600);
        let mut f = opts.open(&tmp).await?;
        f.write_all(data).await?;
        f.flush().await?;
        f.sync_all().await?;
    }
    tokio::fs::rename(tmp, path).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_legacy_node_state_json() {
        let sample = r#"{
          "updateOffset": 421885269,
          "sessions": {
            "123456789": {
              "settings": {
                "model": "gemini-4-neon-medium",
                "effort": "medium",
                "mode": "accept-edits",
                "sandbox": false,
                "addDirs": [],
                "sttProvider": "none"
              },
              "conversationId": "00000000-0000-0000-0000-000000000001",
              "conversationTitle": "聊天",
              "contextTokens": "117.2k",
              "contextPercentage": 11
            }
          }
        }"#;
        let parsed: BotStateFile = serde_json::from_str(sample).expect("parse legacy state");
        assert_eq!(parsed.update_offset, 421885269);
        let s = parsed.sessions.get("123456789").unwrap();
        assert_eq!(s.conversation_id.as_deref(), Some("00000000-0000-0000-0000-000000000001"));
        assert_eq!(s.context_percentage, Some(11));
        assert_eq!(s.settings.model, "gemini-4-neon-medium");
    }

    #[test]
    fn backs_up_corrupt_state_file_before_resetting() {
        let dir = std::env::temp_dir().join(format!("agy-tg-rs-corrupt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        std::fs::write(&path, "{broken json").unwrap();

        let store = StateStore::load(&path).unwrap();
        assert_eq!(store.path, path);
        assert!(!path.exists());
        let has_backup = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with("state.json.corrupt."));
        assert!(has_backup);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn failed_offset_write_does_not_advance_the_checkpoint() {
        let dir = std::env::temp_dir().join(format!("agy-offset-{}", std::process::id()));
        let path = dir.join("state.json");
        let store = StateStore::load(&path).unwrap();
        store.set_update_offset(10).await.unwrap();
        let tmp = path.with_extension("json.tmp");
        std::fs::create_dir(&tmp).unwrap();
        assert!(store.set_update_offset(20).await.is_err());
        assert_eq!(store.update_offset().await, 10);
        std::fs::remove_dir(tmp).unwrap();
        store.persist().await.unwrap();
        assert_eq!(StateStore::load(&path).unwrap().update_offset().await, 10);
        store.set_update_offset(20).await.unwrap();
        assert_eq!(store.update_offset().await, 20);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn serialized_concurrent_persists_do_not_corrupt_state() {
        let dir = std::env::temp_dir().join(format!("agy-tg-rs-race-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("state.json");
        let store = std::sync::Arc::new(StateStore::load(&path).unwrap());

        let mut tasks = Vec::new();
        for i in 1..=20i64 {
            let st = store.clone();
            tasks.push(tokio::spawn(async move {
                st.set_update_offset(i).await.unwrap();
            }));
        }
        for t in tasks {
            t.await.unwrap();
        }

        let reloaded = StateStore::load(&path).unwrap();
        assert_eq!(reloaded.update_offset().await, 20);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn epoch_prevents_stale_conversation_writeback_after_new() {
        let mut session = ChatSession {
            conversation_id: Some("conv-old".to_string()),
            session_epoch: 1,
            ..Default::default()
        };
        let job_start_epoch = session.session_epoch;
        let started_unbound = session.conversation_id.is_none();

        // User sends `/new` mid-flight
        session.conversation_id = None;
        session.session_epoch = session.session_epoch.wrapping_add(1);

        // Old job finishes and tries to write back `conv-old`
        if session.session_epoch == job_start_epoch
            && started_unbound
            && session.conversation_id.is_none()
        {
            session.conversation_id = Some("conv-old".to_string());
        }
        assert_eq!(session.conversation_id, None);
        assert_eq!(session.session_epoch, 2);
    }
}
