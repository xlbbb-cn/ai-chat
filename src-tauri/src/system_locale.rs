// The OS user-interface language, read once at startup.
//
// The frontend can only see `navigator.language`, which on Windows is WebView2's
// preferred-language list — not necessarily the Windows UI language. The value
// read here is written into `config.json` on the first launch (see `setup` in
// lib.rs), so the UI opens in a language the user can read and a later change
// of the system language cannot silently switch the app again.
//
// The mapping mirrors `detectSystemLocale()` in `src/i18n/index.tsx`: every
// Chinese tag (Traditional regions included) reads Simplified, everything else
// English.

/// Locales bundled by the frontend (`src/i18n/index.tsx`, `LOCALES`), plus
/// `zh-TW` — bundled before 3.14, read by the frontend as `zh-CN`.
const SUPPORTED: [&str; 3] = ["en", "zh-CN", "zh-TW"];

/// Is `value` a locale the frontend can render?
///
/// A config carrying anything else (older build, hand edit) counts as "never
/// chosen" and gets claimed again on the next start.
pub fn is_supported(value: &str) -> bool {
    SUPPORTED.contains(&value)
}

/// Best-effort match of the OS user-interface language to a bundled locale.
///
/// `None` means the platform reads nothing (no locale environment variable on
/// Linux, `defaults` unavailable on macOS): the caller leaves `language`
/// unset and the frontend's own detection decides.
pub fn detect() -> Option<&'static str> {
    from_tag(&crate::platform::locale_tag()?)
}

/// Map a locale tag (`zh_CN`, `zh-Hant-TW`, `de-DE`, …) to a bundled locale.
///
/// Unknown languages land on English: it is the fallback every message key
/// already falls back to, so pinning it is the honest outcome.
fn from_tag(tag: &str) -> Option<&'static str> {
    let tag = tag.trim().to_ascii_lowercase();
    if tag.is_empty() {
        return None;
    }
    // Every Chinese tag (Taiwan, Hong Kong, Macau, `Hant`) reads Simplified:
    // it is the only Chinese locale bundled.
    if tag.starts_with("zh") {
        return Some("zh-CN");
    }
    Some("en")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_chinese_tag_reads_simplified() {
        assert_eq!(from_tag("zh-CN"), Some("zh-CN"));
        assert_eq!(from_tag("zh_Hans_CN"), Some("zh-CN"));
        assert_eq!(from_tag("zh-SG"), Some("zh-CN"));
        assert_eq!(from_tag("zh"), Some("zh-CN"));
        assert_eq!(from_tag("zh-TW"), Some("zh-CN"));
        assert_eq!(from_tag("zh-HK"), Some("zh-CN"));
        assert_eq!(from_tag("zh_MO"), Some("zh-CN"));
        assert_eq!(from_tag("zh-Hant"), Some("zh-CN"));
        assert_eq!(from_tag("zh-hant-tw"), Some("zh-CN"));
    }

    #[test]
    fn other_languages_pin_english() {
        assert_eq!(from_tag("en-US"), Some("en"));
        assert_eq!(from_tag("de-DE"), Some("en"));
        assert_eq!(from_tag("ja_JP.UTF-8"), Some("en"));
        assert_eq!(from_tag("  EN-gb  "), Some("en"));
    }

    #[test]
    fn nothing_to_read_stays_unset() {
        assert_eq!(from_tag(""), None);
        assert_eq!(from_tag("   "), None);
    }

    #[test]
    fn only_bundled_locales_are_supported() {
        assert!(is_supported("en"));
        assert!(is_supported("zh-CN"));
        // Readable by the frontend: a pre-3.14 config keeps its choice instead
        // of being claimed again.
        assert!(is_supported("zh-TW"));
        assert!(!is_supported("zh-HK"));
        assert!(!is_supported("EN"));
        assert!(!is_supported(""));
    }

    /// Whatever this machine reports, it must be something the frontend has.
    #[test]
    fn detection_matches_a_bundled_locale() {
        if let Some(locale) = detect() {
            assert!(is_supported(locale), "unexpected locale '{locale}'");
        }
    }
}
