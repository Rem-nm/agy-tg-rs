use anyhow::{bail, Context, Result};
use serde::Deserialize;
use std::fmt;
use std::path::{Path, PathBuf};

use crate::i18n::Lang;

#[derive(Debug, Clone, Deserialize)]
pub struct AppConfig {
    pub defaults: DefaultsConfig,
    pub bots: Vec<BotRawConfig>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DefaultsConfig {
    #[serde(default = "default_agy_bin")]
    pub agy_bin: PathBuf,
    #[serde(default = "default_workspace")]
    pub workspace: PathBuf,
    #[serde(default = "default_projects_root")]
    #[allow(dead_code)]
    pub projects_root: PathBuf,
    #[serde(default = "default_agy_db_path")]
    pub agy_db_path: PathBuf,
    #[serde(default = "default_profiles_file")]
    pub profiles_file: PathBuf,
    #[serde(default = "default_lock_file")]
    pub lock_file: PathBuf,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    #[serde(default = "default_max_output_bytes")]
    pub max_output_bytes: usize,
    #[serde(default = "default_max_message_chars")]
    pub max_message_chars: usize,
    #[serde(default = "default_max_queue_size")]
    pub max_queue_size: usize,
    #[serde(default = "default_global_max_concurrency")]
    pub global_max_concurrency: usize,
    #[serde(default)]
    pub allow_dangerously_skip_permissions: bool,
    #[serde(default)]
    pub allow_sandbox_disable: bool,
    #[serde(default)]
    pub language: Lang,
}

impl DefaultsConfig {
    // Apply the global policy even to sessions saved before the policy changed.
    pub fn sandbox_enabled(&self, requested: bool) -> bool {
        requested || !self.allow_sandbox_disable
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct BotRawConfig {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub token_env: String,
    pub allowed_user_ids: Vec<i64>,
    #[serde(default = "default_true")]
    pub private_only: bool,
    #[serde(default)]
    pub hide_main_keyboard: bool,
    #[serde(default = "default_true")]
    pub telemetry_post_prompt: bool,
    #[serde(default = "default_model")]
    pub default_model: String,
    #[serde(default = "default_effort")]
    pub default_effort: String,
    #[serde(default = "default_mode")]
    pub default_mode: String,
    #[serde(default)]
    pub default_sandbox: bool,
    #[serde(default)]
    pub auto_compact_pct: Option<u8>,
    #[serde(default)]
    pub pinned_conversation_id: Option<String>,
    pub state_file: PathBuf,
    pub temp_dir: PathBuf,
    #[serde(default)]
    pub workspace: Option<PathBuf>,
    #[serde(default)]
    pub language: Option<Lang>,
}

/// Resolved runtime configuration for a single Bot instance.
/// Custom Debug redacts `token` so secrets can never leak into logs.
#[derive(Clone)]
pub struct BotConfig {
    pub id: String,
    pub name: String,
    pub token: String,
    pub allowed_user_ids: Vec<i64>,
    pub private_only: bool,
    pub hide_main_keyboard: bool,
    pub telemetry_post_prompt: bool,
    pub default_model: String,
    pub default_effort: String,
    pub default_mode: String,
    pub default_sandbox: bool,
    pub auto_compact_pct: Option<u8>,
    pub pinned_conversation_id: Option<String>,
    pub state_file: PathBuf,
    pub temp_dir: PathBuf,
    pub workspace: PathBuf,
    pub language: Lang,
}

impl fmt::Debug for BotConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BotConfig")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("token", &"***REDACTED***")
            .field("allowed_user_ids", &self.allowed_user_ids)
            .field("private_only", &self.private_only)
            .field("hide_main_keyboard", &self.hide_main_keyboard)
            .field("default_model", &self.default_model)
            .field("state_file", &self.state_file)
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedConfig {
    pub defaults: DefaultsConfig,
    pub bots: Vec<BotConfig>,
}

#[cfg(unix)]
fn env_permission_warning(path: &Path, mode: u32) -> Option<String> {
    (mode & 0o077 != 0).then(|| {
        format!(
            "SECURITY WARNING: env file {:?} has mode {:04o}. Group or other users have access. Run chmod 600 on this file.",
            path, mode & 0o7777
        )
    })
}

fn open_env(path: &Path) -> std::io::Result<dotenvy::Iter<std::fs::File>> {
    let file = std::fs::File::open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Some(warning) = env_permission_warning(path, file.metadata()?.permissions().mode()) {
            // The init and add-bot wizards also load configs before tracing is initialized.
            eprintln!("{warning}");
        }
    }
    Ok(dotenvy::from_read_iter(file))
}

// Match dotenvy's nearest-file search, retaining the path to check the opened file.
fn find_dotenv(dir: &Path) -> Option<PathBuf> {
    for parent in dir.ancestors() {
        let path = parent.join(".env");
        match path.metadata() {
            Ok(meta) if meta.is_file() => return Some(path),
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return None,
            _ => {}
        }
    }
    None
}

impl ResolvedConfig {
    pub fn load(config_path: &Path, env_file: Option<&Path>) -> Result<Self> {
        let mut env_map = std::collections::HashMap::<String, String>::new();
        if let Some(env_path) = env_file {
            let iter = open_env(env_path)
                .with_context(|| format!("failed to load env file {}", env_path.display()))?;
            for item in iter {
                let (k, v) = item
                    .with_context(|| format!("invalid entry in env file {}", env_path.display()))?;
                env_map.insert(k, v);
            }
        } else if let Some(iter) = std::env::current_dir()
            .ok()
            .and_then(|dir| find_dotenv(&dir))
            .and_then(|path| open_env(&path).ok())
        {
            for (k, v) in iter.flatten() {
                env_map.entry(k).or_insert(v);
            }
        }

        let raw = std::fs::read_to_string(config_path)
            .with_context(|| format!("failed to read config file {}", config_path.display()))?;
        let parsed: AppConfig = toml::from_str(&raw)
            .with_context(|| format!("failed to parse TOML config {}", config_path.display()))?;

        if parsed.bots.is_empty() {
            bail!("config must define at least one [[bots]] entry");
        }
        validate_executable(&parsed.defaults.agy_bin)?;

        let mut seen_ids = std::collections::HashSet::new();
        let mut seen_state_files = std::collections::HashSet::new();
        let mut seen_temp_dirs = std::collections::HashSet::new();
        let mut seen_token_envs = std::collections::HashSet::new();
        let mut seen_tokens = std::collections::HashSet::new();
        let mut bots = Vec::with_capacity(parsed.bots.len());
        for b in parsed.bots {
            if b.id.trim().is_empty() || !seen_ids.insert(b.id.clone()) {
                bail!("duplicate or empty bot id in config: {}", b.id);
            }
            if !seen_state_files.insert(b.state_file.clone()) {
                bail!(
                    "duplicate state_file '{}' across multiple bots (each bot must have its own state_file)",
                    b.state_file.display()
                );
            }
            if !seen_temp_dirs.insert(b.temp_dir.clone()) {
                bail!(
                    "duplicate temp_dir '{}' across multiple bots (each bot must have its own temp_dir)",
                    b.temp_dir.display()
                );
            }
            if b.token_env.trim().is_empty() || !seen_token_envs.insert(b.token_env.clone()) {
                bail!(
                    "duplicate or empty token_env '{}' across multiple bots (each bot must use a distinct env var)",
                    b.token_env
                );
            }
            // Compliance & security red line: never run an open bot without a user whitelist.
            if b.allowed_user_ids.is_empty() {
                bail!("bot '{}' must specify non-empty allowed_user_ids", b.id);
            }
            let token = env_map
                .get(&b.token_env)
                .cloned()
                .or_else(|| std::env::var(&b.token_env).ok())
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "missing env var '{}' for bot '{}' (tokens must be injected via chmod 600 env file)",
                        b.token_env,
                        b.id
                    )
                })?
                .trim()
                .to_string();
            if token.is_empty() {
                bail!("env var '{}' for bot '{}' is empty", b.token_env, b.id);
            }
            if !seen_tokens.insert(token.clone()) {
                bail!(
                    "duplicate bot token detected for bot '{}' (each bot must have a unique Telegram Bot Token)",
                    b.id
                );
            }
            let name = if b.name.is_empty() {
                b.id.clone()
            } else {
                b.name
            };
            let workspace = b.workspace.unwrap_or_else(|| parsed.defaults.workspace.clone());
            let language = b.language.unwrap_or(parsed.defaults.language);
            bots.push(BotConfig {
                id: b.id,
                name,
                token,
                allowed_user_ids: b.allowed_user_ids,
                private_only: b.private_only,
                hide_main_keyboard: b.hide_main_keyboard,
                telemetry_post_prompt: b.telemetry_post_prompt,
                default_model: b.default_model,
                default_effort: b.default_effort,
                default_mode: b.default_mode,
                default_sandbox: parsed.defaults.sandbox_enabled(b.default_sandbox),
                auto_compact_pct: b.auto_compact_pct,
                pinned_conversation_id: b.pinned_conversation_id,
                state_file: b.state_file,
                temp_dir: b.temp_dir,
                workspace,
                language,
            });
        }

        Ok(Self {
            defaults: parsed.defaults,
            bots,
        })
    }
}

fn home_dir() -> PathBuf {
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/root"))
}

fn default_agy_bin() -> PathBuf {
    home_dir().join(".local/bin/agy")
}
fn default_workspace() -> PathBuf {
    home_dir()
}
fn default_projects_root() -> PathBuf {
    home_dir()
}
fn default_agy_db_path() -> PathBuf {
    home_dir().join(".gemini/antigravity-cli/conversation_summaries.db")
}
fn default_profiles_file() -> PathBuf {
    PathBuf::from("/opt/agy-tg-rs/data/conversation-profiles.json")
}
fn default_lock_file() -> PathBuf {
    PathBuf::from("/tmp/agy-tg-rs.lock")
}
fn default_timeout_secs() -> u64 {
    1800
}
fn default_max_output_bytes() -> usize {
    20_000_000
}
fn default_max_message_chars() -> usize {
    3900
}
fn default_max_queue_size() -> usize {
    8
}
fn default_global_max_concurrency() -> usize {
    2
}
fn default_true() -> bool {
    true
}
fn default_model() -> String {
    "gemini-4-neon-medium".to_string()
}
fn default_effort() -> String {
    "medium".to_string()
}
fn default_mode() -> String {
    "accept-edits".to_string()
}

fn validate_executable(path: &Path) -> Result<()> {
    let meta = std::fs::metadata(path).with_context(|| {
        format!(
            "agy_bin '{}' does not exist or is not accessible by current user",
            path.display()
        )
    })?;
    if !meta.is_file() {
        bail!("agy_bin '{}' is not a regular file", path.display());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 {
            bail!("agy_bin '{}' is not executable", path.display());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omitted_flags_and_example_enforce_sandbox() {
        let defaults: DefaultsConfig = toml::from_str("").unwrap();
        let example: AppConfig = toml::from_str(include_str!("../config.example.toml")).unwrap();
        for config in [defaults, example.defaults] {
            assert!(!config.allow_dangerously_skip_permissions);
            assert!(!config.allow_sandbox_disable);
            assert!(config.sandbox_enabled(false));
        }
        assert!(example.bots.iter().all(|bot| bot.default_sandbox));
    }

    #[cfg(unix)]
    #[test]
    fn env_warning_covers_every_group_and_other_permission() {
        let path = Path::new("secrets.env");
        for mode in [0o400, 0o600, 0o100700] {
            assert!(env_permission_warning(path, mode).is_none());
        }
        for mode in [0o640, 0o620, 0o610, 0o604, 0o602, 0o601, 0o100644] {
            let warning = env_permission_warning(path, mode).unwrap();
            assert!(warning.contains("secrets.env"));
            assert!(warning.contains("chmod 600"));
        }
    }

    #[test]
    fn rejects_missing_agy_bin_and_duplicate_state_file() {
        let dir = std::env::temp_dir().join(format!("agy-tg-rs-cfg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("AGY_TG_RS_TEST_TOK_1", "tok1");
        std::env::set_var("AGY_TG_RS_TEST_TOK_2", "tok2");

        let bad_bin = dir.join("bad_bin.toml");
        std::fs::write(
            &bad_bin,
            r#"
[defaults]
agy_bin = "/nonexistent/path/to/agy"
[[bots]]
id = "b1"
token_env = "AGY_TG_RS_TEST_TOK_1"
allowed_user_ids = [12345]
state_file = "/tmp/s1.json"
temp_dir = "/tmp/t1"
"#,
        )
        .unwrap();
        let err = ResolvedConfig::load(&bad_bin, None).unwrap_err().to_string();
        assert!(err.contains("agy_bin"), "unexpected err: {err}");

        let dup_state = dir.join("dup_state.toml");
        std::fs::write(
            &dup_state,
            r#"
[defaults]
agy_bin = "/bin/sh"
[[bots]]
id = "b1"
token_env = "AGY_TG_RS_TEST_TOK_1"
allowed_user_ids = [12345]
state_file = "/tmp/shared.json"
temp_dir = "/tmp/t1"
[[bots]]
id = "b2"
token_env = "AGY_TG_RS_TEST_TOK_2"
allowed_user_ids = [12345]
state_file = "/tmp/shared.json"
temp_dir = "/tmp/t2"
"#,
        )
        .unwrap();
        let err2 = ResolvedConfig::load(&dup_state, None).unwrap_err().to_string();
        assert!(err2.contains("duplicate state_file"), "unexpected err: {err2}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_duplicate_token_env_and_duplicate_token() {
        let dir = std::env::temp_dir().join(format!("agy-tg-rs-cfg-tok-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let secret_val = "999999:SUPER_SECRET_DUP_TOKEN_VALUE";
        std::env::set_var("AGY_TG_RS_DUP_ENV_A", secret_val);
        std::env::set_var("AGY_TG_RS_DUP_ENV_B", secret_val);

        let dup_env = dir.join("dup_env.toml");
        std::fs::write(
            &dup_env,
            r#"
[defaults]
agy_bin = "/bin/sh"
[[bots]]
id = "bot-1"
token_env = "AGY_TG_RS_DUP_ENV_A"
allowed_user_ids = [12345]
state_file = "/tmp/s_dup_env_1.json"
temp_dir = "/tmp/t_dup_env_1"
[[bots]]
id = "bot_1"
token_env = "AGY_TG_RS_DUP_ENV_A"
allowed_user_ids = [12345]
state_file = "/tmp/s_dup_env_2.json"
temp_dir = "/tmp/t_dup_env_2"
"#,
        )
        .unwrap();
        let err_env = ResolvedConfig::load(&dup_env, None).unwrap_err().to_string();
        assert!(
            err_env.contains("duplicate or empty token_env"),
            "unexpected err: {err_env}"
        );

        let dup_tok = dir.join("dup_tok.toml");
        std::fs::write(
            &dup_tok,
            r#"
[defaults]
agy_bin = "/bin/sh"
[[bots]]
id = "b1"
token_env = "AGY_TG_RS_DUP_ENV_A"
allowed_user_ids = [12345]
state_file = "/tmp/s_dup_tok_1.json"
temp_dir = "/tmp/t_dup_tok_1"
[[bots]]
id = "b2"
token_env = "AGY_TG_RS_DUP_ENV_B"
allowed_user_ids = [12345]
state_file = "/tmp/s_dup_tok_2.json"
temp_dir = "/tmp/t_dup_tok_2"
"#,
        )
        .unwrap();
        let err_tok = ResolvedConfig::load(&dup_tok, None).unwrap_err().to_string();
        assert!(
            err_tok.contains("duplicate bot token"),
            "unexpected err: {err_tok}"
        );
        assert!(
            !err_tok.contains(secret_val),
            "error message must never leak plaintext token: {err_tok}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn env_file_takes_precedence_over_stale_process_env() {
        let dir = std::env::temp_dir().join(format!("agy-tg-rs-cfg-env-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::env::set_var("AGY_TG_RS_STALE_TEST_TOK", "stale_shell_token");

        let env_path = dir.join("secrets.env");
        std::fs::write(&env_path, "AGY_TG_RS_STALE_TEST_TOK=fresh_env_file_token\n").unwrap();
        let cfg_path = dir.join("config.toml");
        std::fs::write(
            &cfg_path,
            r#"
[defaults]
agy_bin = "/bin/sh"
[[bots]]
id = "b1"
token_env = "AGY_TG_RS_STALE_TEST_TOK"
allowed_user_ids = [12345]
state_file = "/tmp/s_env_override.json"
temp_dir = "/tmp/t_env_override"
"#,
        )
        .unwrap();

        let resolved = ResolvedConfig::load(&cfg_path, Some(&env_path)).unwrap();
        assert!(resolved.bots[0].default_sandbox);
        let legacy = std::fs::read_to_string(&cfg_path).unwrap().replace(
            "[defaults]",
            "[defaults]\nallow_dangerously_skip_permissions = true\nallow_sandbox_disable = true",
        );
        std::fs::write(&cfg_path, legacy).unwrap();
        let legacy = ResolvedConfig::load(&cfg_path, Some(&env_path)).unwrap();
        assert!(!legacy.bots[0].default_sandbox);
        assert_eq!(resolved.bots[0].token, "fresh_env_file_token");
        // Verify process environment was NOT mutated by --env-file loading.
        assert_eq!(
            std::env::var("AGY_TG_RS_STALE_TEST_TOK").unwrap(),
            "stale_shell_token"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
