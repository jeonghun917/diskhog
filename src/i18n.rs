//! Tiny two-language (English / Korean) message support.

/// Output language.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    En,
    Ko,
}

impl Lang {
    /// Pick the string for this language.
    pub fn pick<'a>(self, en: &'a str, ko: &'a str) -> &'a str {
        match self {
            Lang::En => en,
            Lang::Ko => ko,
        }
    }

    /// Parse a `--lang` value such as `ko`, `en`, `ko-KR`, `en_US.UTF-8`.
    pub fn parse(s: &str) -> Option<Lang> {
        let s = s.trim().to_ascii_lowercase();
        if s.starts_with("ko") {
            Some(Lang::Ko)
        } else if s.starts_with("en") {
            Some(Lang::En)
        } else {
            None
        }
    }

    /// Detect the language from `DISKHOG_LANG`, then the OS UI language.
    pub fn detect() -> Lang {
        if let Some(lang) = std::env::var("DISKHOG_LANG").ok().and_then(|v| Lang::parse(&v)) {
            return lang;
        }
        if crate::platform::ui_language_is_korean() { Lang::Ko } else { Lang::En }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_locale_strings() {
        assert_eq!(Lang::parse("ko"), Some(Lang::Ko));
        assert_eq!(Lang::parse("ko_KR.UTF-8"), Some(Lang::Ko));
        assert_eq!(Lang::parse("EN-us"), Some(Lang::En));
        assert_eq!(Lang::parse("fr"), None);
    }
}
