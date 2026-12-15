use crate::config::BotConfig;

pub fn is_authorized(bot: &BotConfig, user_id: i64, chat_type: &str) -> bool {
    if bot.private_only && chat_type != "private" {
        return false;
    }
    bot.allowed_user_ids.contains(&user_id)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::path::PathBuf;

    pub(in crate::router) fn sample_bot(private_only: bool) -> BotConfig {
        BotConfig {
            id: "test".into(),
            name: "test".into(),
            token: "tok".into(),
            allowed_user_ids: vec![123456789],
            private_only,
            hide_main_keyboard: false,
            telemetry_post_prompt: true,
            default_model: "gemini-4-neon-medium".into(),
            default_effort: "medium".into(),
            default_mode: "accept-edits".into(),
            default_sandbox: false,
            auto_compact_pct: None,
            pinned_conversation_id: None,
            state_file: PathBuf::from("/tmp/s.json"),
            temp_dir: PathBuf::from("/tmp/t"),
            workspace: PathBuf::from("/tmp"),
            language: crate::i18n::Lang::Zh,
        }
    }

    #[test]
    fn enforces_whitelist_and_private_only() {
        let bot = sample_bot(true);
        assert!(is_authorized(&bot, 123456789, "private"));
        assert!(!is_authorized(&bot, 123456789, "group"));
        assert!(!is_authorized(&bot, 999999, "private"));
    }
}
