use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    Zh,
    En,
    Ja,
    Ko,
    De,
    Fr,
    Es,
    Ru,
}

pub const ALL_LANGS: &[Lang] = &[
    Lang::Zh,
    Lang::En,
    Lang::Ja,
    Lang::Ko,
    Lang::De,
    Lang::Fr,
    Lang::Es,
    Lang::Ru,
];

impl Lang {
    pub fn code(self) -> &'static str {
        match self {
            Lang::Zh => "zh",
            Lang::En => "en",
            Lang::Ja => "ja",
            Lang::Ko => "ko",
            Lang::De => "de",
            Lang::Fr => "fr",
            Lang::Es => "es",
            Lang::Ru => "ru",
        }
    }

    pub fn native_name(self) -> &'static str {
        match self {
            Lang::Zh => "简体中文",
            Lang::En => "English",
            Lang::Ja => "日本語",
            Lang::Ko => "한국어",
            Lang::De => "Deutsch",
            Lang::Fr => "Français",
            Lang::Es => "Español",
            Lang::Ru => "Русский",
        }
    }

    pub fn parse_loose(raw: &str) -> Option<Self> {
        let lower = raw.trim().to_ascii_lowercase();
        match lower.as_str() {
            "zh" | "zh-cn" | "zh_cn" | "cn" | "chinese" | "中文" | "简体中文" | "1" => Some(Lang::Zh),
            "en" | "en-us" | "en_us" | "english" | "英文" | "2" => Some(Lang::En),
            "ja" | "jp" | "ja-jp" | "japanese" | "日本語" | "日语" | "3" => Some(Lang::Ja),
            "ko" | "kr" | "ko-kr" | "korean" | "한국어" | "韩语" | "4" => Some(Lang::Ko),
            "de" | "de-de" | "german" | "deutsch" | "德语" | "5" => Some(Lang::De),
            "fr" | "fr-fr" | "french" | "français" | "francais" | "法语" | "6" => Some(Lang::Fr),
            "es" | "es-es" | "spanish" | "español" | "espanol" | "西班牙语" | "7" => Some(Lang::Es),
            "ru" | "ru-ru" | "russian" | "русский" | "俄语" | "8" => Some(Lang::Ru),
            _ => None,
        }
    }

    /// Pick the localized string for `(zh, en, ja, ko, de, fr, es, ru)`.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    pub fn pick<'a>(
        self,
        zh: &'a str,
        en: &'a str,
        ja: &'a str,
        ko: &'a str,
        de: &'a str,
        fr: &'a str,
        es: &'a str,
        ru: &'a str,
    ) -> &'a str {
        match self {
            Lang::Zh => zh,
            Lang::En => en,
            Lang::Ja => ja,
            Lang::Ko => ko,
            Lang::De => de,
            Lang::Fr => fr,
            Lang::Es => es,
            Lang::Ru => ru,
        }
    }
}

impl fmt::Display for Lang {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_8_language_codes_and_aliases() {
        assert_eq!(Lang::parse_loose("zh-CN"), Some(Lang::Zh));
        assert_eq!(Lang::parse_loose("en"), Some(Lang::En));
        assert_eq!(Lang::parse_loose("jp"), Some(Lang::Ja));
        assert_eq!(Lang::parse_loose("kr"), Some(Lang::Ko));
        assert_eq!(Lang::parse_loose("de"), Some(Lang::De));
        assert_eq!(Lang::parse_loose("fr"), Some(Lang::Fr));
        assert_eq!(Lang::parse_loose("es"), Some(Lang::Es));
        assert_eq!(Lang::parse_loose("ru"), Some(Lang::Ru));
        assert_eq!(Lang::parse_loose("5"), Some(Lang::De));
        assert_eq!(Lang::parse_loose("8"), Some(Lang::Ru));
        assert_eq!(Lang::parse_loose("unknown"), None);
        assert_eq!(Lang::Ru.pick("中", "EN", "日", "한", "DE", "FR", "ES", "RU"), "RU");
    }
}
