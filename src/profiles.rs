use anyhow::{Context, Result};
use regex::Regex;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::config::BotConfig;
use crate::i18n::Lang;
use crate::state::ChatSession;

#[derive(Debug, Clone, Default)]
pub struct ConversationProfile {
    #[allow(dead_code)]
    pub name: Option<String>,
    pub hide_progress: bool,
    pub hide_telemetry: bool,
    pub hide_intermediate: bool,
    pub memory_text: String,
    pub memory_source: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct MemoryFileEntry {
    pub label: String,
    pub path: PathBuf,
    pub size_bytes: u64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProfileEntry {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    hide_progress: bool,
    #[serde(default)]
    hide_telemetry: bool,
    #[serde(default)]
    hide_intermediate: Option<bool>,
    #[serde(default)]
    memory: Option<String>,
    #[serde(default)]
    memory_file: Option<String>,
}

fn html_comment_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)<!--.*?-->").expect("valid regex"))
}

pub fn memories_dir_for_profiles(profiles_path: &Path) -> PathBuf {
    profiles_path
        .parent()
        .unwrap_or_else(|| Path::new("/tmp"))
        .join("memories")
}

pub fn read_cleaned_memory_file(path: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(path).ok()?;
    let cleaned = html_comment_re().replace_all(&raw, "").trim().to_string();
    Some(cleaned)
}

/// Hot-loads conversation profile and associated Markdown memory file from `conversation-profiles.json`.
pub fn load_conversation_profile(
    profiles_path: &Path,
    conversation_id: Option<&str>,
) -> ConversationProfile {
    let Some(cid) = conversation_id.filter(|s| !s.trim().is_empty()) else {
        return ConversationProfile::default();
    };
    let Ok(raw) = std::fs::read_to_string(profiles_path) else {
        return ConversationProfile::default();
    };
    let Ok(all) = serde_json::from_str::<HashMap<String, ProfileEntry>>(&raw) else {
        return ConversationProfile::default();
    };
    let Some(entry) = all.get(cid) else {
        return ConversationProfile::default();
    };

    let mut memory_text = entry
        .memory
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    let mut memory_source = None;

    if let Some(mem_file) = entry
        .memory_file
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let p = PathBuf::from(mem_file);
        if let Some(cleaned) = read_cleaned_memory_file(&p) {
            memory_source = Some(p);
            if !cleaned.is_empty() {
                if memory_text.is_empty() {
                    memory_text = cleaned;
                } else {
                    memory_text = format!("{memory_text}\n\n{cleaned}");
                }
            }
        }
    }

    ConversationProfile {
        name: entry.name.clone(),
        hide_progress: entry.hide_progress,
        hide_telemetry: entry.hide_telemetry,
        hide_intermediate: entry.hide_intermediate.unwrap_or(entry.hide_progress),
        memory_text,
        memory_source,
    }
}

/// Resolves the effective profile combining `conversation-profiles.json` with per-chat live overrides
/// (`session.settings.memory_file` / `memory_disabled`).
pub fn resolve_effective_profile(
    profiles_path: &Path,
    session: &ChatSession,
) -> ConversationProfile {
    let mut prof = load_conversation_profile(profiles_path, session.conversation_id.as_deref());

    if session.settings.memory_disabled {
        prof.memory_text.clear();
        prof.memory_source = None;
        return prof;
    }

    if let Some(ref custom) = session
        .settings
        .memory_file
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let p = PathBuf::from(custom);
        if let Some(cleaned) = read_cleaned_memory_file(&p) {
            prof.memory_text = cleaned;
            prof.memory_source = Some(p);
        } else {
            prof.memory_text.clear();
            prof.memory_source = Some(p);
        }
    }

    prof
}

/// Effective interface mode (`true` = 极简模式(聊天), `false` = 正常模式).
pub fn is_minimal_mode(
    bot: &BotConfig,
    session: &ChatSession,
    profile: &ConversationProfile,
) -> bool {
    match session.settings.minimal_mode {
        Some(v) => v,
        None => bot.hide_main_keyboard || profile.hide_progress,
    }
}

/// Lists available Markdown memory files from `<profiles_dir>/memories/` plus any paths
/// configured inside `conversation-profiles.json`.
pub fn list_memory_files(profiles_path: &Path) -> Vec<MemoryFileEntry> {
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    let mut profile_names: HashMap<PathBuf, String> = HashMap::new();

    if let Ok(raw) = std::fs::read_to_string(profiles_path) {
        if let Ok(all) = serde_json::from_str::<HashMap<String, ProfileEntry>>(&raw) {
            for entry in all.values() {
                if let Some(mf) = entry.memory_file.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    let p = PathBuf::from(mf);
                    if let Some(ref n) = entry.name {
                        profile_names.insert(p.clone(), n.clone());
                    }
                    if p.is_file() && seen.insert(p.clone()) {
                        let size_bytes = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                        let label = derive_memory_label(&p, profile_names.get(&p).map(String::as_str));
                        entries.push(MemoryFileEntry {
                            label,
                            path: p,
                            size_bytes,
                        });
                    }
                }
            }
        }
    }

    let mem_dir = memories_dir_for_profiles(profiles_path);
    if let Ok(read_dir) = std::fs::read_dir(&mem_dir) {
        for item in read_dir.flatten() {
            let p = item.path();
            let is_md = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("md"))
                .unwrap_or(false);
            if p.is_file() && is_md && seen.insert(p.clone()) {
                let size_bytes = item.metadata().map(|m| m.len()).unwrap_or(0);
                let label = derive_memory_label(&p, profile_names.get(&p).map(String::as_str));
                entries.push(MemoryFileEntry {
                    label,
                    path: p,
                    size_bytes,
                });
            }
        }
    }

    entries.sort_by(|a, b| a.label.cmp(&b.label));
    entries
}

fn derive_memory_label(path: &Path, profile_name: Option<&str>) -> String {
    let fname = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("memory.md");
    if let Some(n) = profile_name.filter(|s| !s.trim().is_empty()) {
        return format!("{n} ({})", short_stem(fname));
    }
    if let Some(cleaned) = read_cleaned_memory_file(path) {
        for line in cleaned.lines() {
            let trimmed = line.trim().trim_start_matches('#').trim();
            if !trimmed.is_empty() {
                let title: String = trimmed.chars().take(18).collect();
                return format!("{title} ({})", short_stem(fname));
            }
        }
    }
    fname.to_string()
}

fn short_stem(fname: &str) -> String {
    let stem = fname.strip_suffix(".md").unwrap_or(fname);
    if stem.chars().count() > 10 {
        let s: String = stem.chars().take(8).collect();
        format!("{s}…")
    } else {
        stem.to_string()
    }
}

fn set_owner_only_perms(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    }
}

/// Create (if absent) a guided Markdown memory file in the active language.
pub fn create_template_memory_file(
    profiles_path: &Path,
    file_stem: &str,
    title_hint: Option<&str>,
    lang: Lang,
) -> Result<PathBuf> {
    let mem_dir = memories_dir_for_profiles(profiles_path);
    std::fs::create_dir_all(&mem_dir)
        .with_context(|| format!("failed to create memories dir {}", mem_dir.display()))?;
    let safe_stem: String = file_stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .take(48)
        .collect();
    let path = mem_dir.join(format!("{safe_stem}.md"));
    if !path.exists() {
        let default_heading = lang.pick(
            "专属记忆",
            "Conversation Memory",
            "専用メモリ",
            "전용 메모리",
            "Konversationsspeicher",
            "Mémoire de conversation",
            "Memoria de conversación",
            "Память диалога",
        );
        let heading = title_hint
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(default_heading);
        let template = match lang {
            Lang::Zh => format!(
                "<!-- HTML 注释不会注入给模型，可放心写说明；每轮对话前都会热加载本文件 -->\n\
                 # {heading}\n\n\
                 ## 回复风格与偏好\n\
                 - 默认使用简洁自然的中文交流。\n\n\
                 ## 长期背景与记住的事项\n\
                 - （在 Telegram 发送 `/memory add 内容` 即可直接追加记录）\n"
            ),
            _ => format!(
                "<!-- HTML comments are stripped before injection; this file is hot-reloaded on every turn -->\n\
                 # {heading}\n\n\
                 ## Style & Preferences\n\
                 - Keep responses clear, concise, and helpful.\n\n\
                 ## Long-Term Context & Notes\n\
                 - (Send `/memory add <note>` in Telegram to append directly)\n"
            ),
        };
        write_owner_only(&path, template.as_bytes())
            .with_context(|| format!("failed writing template memory {}", path.display()))?;
    }
    Ok(path)
}

fn write_owner_only(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).write(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path)?;
    f.write_all(bytes)?;
    set_owner_only_perms(path);
    Ok(())
}

pub fn append_memory_line(path: &Path, line: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut current = std::fs::read_to_string(path).unwrap_or_default();
    if !current.is_empty() && !current.ends_with('\n') {
        current.push('\n');
    }
    let trimmed = line.trim();
    if trimmed.starts_with('-') || trimmed.starts_with('#') {
        current.push_str(trimmed);
    } else {
        current.push_str("- ");
        current.push_str(trimmed);
    }
    current.push('\n');
    write_owner_only(path, current.as_bytes())?;
    Ok(())
}

pub fn overwrite_memory_file(path: &Path, content: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut text = content.trim().to_string();
    text.push('\n');
    write_owner_only(path, text.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn hot_loads_memory_and_strips_html_comments() {
        let dir = std::env::temp_dir().join(format!("agy_tg_rs_profile_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let mem_path = dir.join("mem.md");
        let prof_path = dir.join("profiles.json");

        std::fs::File::create(&mem_path)
            .unwrap()
            .write_all(b"<!-- comment -->\n# Persona\nBe friendly.\n<!-- tail -->")
            .unwrap();

        let prof_json = serde_json::json!({
            "conv-1": {
                "name": "聊天",
                "hideProgress": true,
                "hideTelemetry": true,
                "hideIntermediate": true,
                "memoryFile": mem_path.to_string_lossy()
            }
        });
        std::fs::write(&prof_path, prof_json.to_string()).unwrap();

        let p = load_conversation_profile(&prof_path, Some("conv-1"));
        assert!(p.hide_progress);
        assert!(p.hide_telemetry);
        assert!(p.hide_intermediate);
        assert_eq!(p.memory_text, "# Persona\nBe friendly.");
        assert_eq!(p.memory_source.as_deref(), Some(mem_path.as_path()));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn creates_appends_lists_and_resolves_custom_memory() {
        let dir = std::env::temp_dir().join(format!("agy_tg_rs_mem_mgr_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let prof_path = dir.join("conversation-profiles.json");

        let created = create_template_memory_file(&prof_path, "chat_5321", Some("工作助手"), Lang::Zh).unwrap();
        append_memory_line(&created, "回答尽量控制在三点以内").unwrap();

        let listed = list_memory_files(&prof_path);
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].path, created);

        let mut session = ChatSession::default();
        session.settings.memory_file = Some(created.display().to_string());
        let resolved = resolve_effective_profile(&prof_path, &session);
        assert!(resolved.memory_text.contains("回答尽量控制在三点以内"));
        assert!(!resolved.memory_text.contains("<!--"));

        session.settings.memory_disabled = true;
        let disabled = resolve_effective_profile(&prof_path, &session);
        assert!(disabled.memory_text.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
