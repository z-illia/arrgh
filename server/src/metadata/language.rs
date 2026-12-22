//! Language labels for metadata supplied without a language code.

use crate::localization::language;
use whatlang::{detect, Lang};

pub fn field(explicit: Option<&str>, text: &str, configured: Option<&str>) -> Option<String> {
    if let Some(code) = explicit.and_then(language) {
        return Some(code);
    }
    let text = without_markup(text);
    let mut latin = 0;
    let mut cyrillic = 0;
    let mut hangul = 0;
    let mut kana = 0;
    let mut han = 0;
    for ch in text.chars().filter(|ch| ch.is_alphabetic()) {
        match ch {
            'A'..='z' | '\u{00c0}'..='\u{024f}' => latin += 1,
            '\u{0400}'..='\u{052f}' => cyrillic += 1,
            '\u{ac00}'..='\u{d7af}' | '\u{1100}'..='\u{11ff}' => hangul += 1,
            '\u{3040}'..='\u{30ff}' => kana += 1,
            '\u{3400}'..='\u{9fff}' => han += 1,
            _ => {}
        }
    }
    let east_asian = hangul + kana + han;
    let scripts = [latin, cyrillic, east_asian]
        .into_iter()
        .filter(|n| *n > 2)
        .count();
    if scripts > 1 || (hangul > 2 && kana > 2) {
        return None;
    }

    let script_language = if hangul >= 2 {
        Some("ko")
    } else if kana >= 2 {
        Some("ja")
    } else {
        None
    };
    if let Some(code) = script_language {
        return Some(code.into());
    }
    if let Some(info) = detect(&text) {
        let data = info.lang();
        let letters = text.chars().filter(|ch| ch.is_alphabetic()).count();
        // Short strings and Han-only writing are poor evidence for a language.
        // Require both a strong detector result and enough characters to test it.
        if info.confidence() >= 0.86 && letters >= 12 && !(han > 0 && east_asian == han) {
            let code = match data {
                Lang::Ukr => Some("uk"),
                Lang::Rus => Some("ru"),
                Lang::Bel => Some("be"),
                Lang::Bul => Some("bg"),
                Lang::Srp => Some("sr"),
                Lang::Eng => Some("en"),
                Lang::Spa => Some("es"),
                Lang::Por => Some("pt"),
                Lang::Fra => Some("fr"),
                Lang::Deu => Some("de"),
                Lang::Pol => Some("pl"),
                Lang::Ita => Some("it"),
                Lang::Tur => Some("tr"),
                Lang::Tha => Some("th"),
                Lang::Vie => Some("vi"),
                Lang::Ara => Some("ar"),
                Lang::Hin => Some("hi"),
                Lang::Jpn => Some("ja"),
                Lang::Kor => Some("ko"),
                Lang::Cmn => Some("zh"),
                _ => None,
            };
            if let Some(code) = code {
                return Some(code.into());
            }
        }
    }
    let code = configured.and_then(language)?;
    let family = code.split('-').next()?;
    if cyrillic > 2 && !matches!(family, "uk" | "ru" | "be" | "bg" | "sr" | "mk" | "kk")
        || latin > 2
            && matches!(family, "uk" | "ru" | "be" | "bg" | "ko" | "ja" | "zh")
            && !code.ends_with("-latn")
        || han > 2 && !matches!(family, "zh" | "ja" | "ko")
    {
        return None;
    }
    Some(code)
}

pub fn without_markup(text: &str) -> String {
    let mut plain = String::with_capacity(text.len().min(12_000));
    let mut inside_tag = false;
    for ch in text.chars().take(12_000) {
        match ch {
            '<' => inside_tag = true,
            '>' if inside_tag => {
                inside_tag = false;
                plain.push(' ');
            }
            _ if !inside_tag => plain.push(ch),
            _ => {}
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_uses_explicit_then_detected_then_compatible_source_language() {
        assert_eq!(
            field(Some("uk"), "This is a field marked explicitly", Some("en")).as_deref(),
            Some("uk")
        );
        assert_eq!(
            field(None, "마법의 비밀", Some("en")).as_deref(),
            Some("ko")
        );
        assert_eq!(field(None, "Мир", Some("ru")).as_deref(), Some("ru"));
        assert_eq!(field(None, "Історія manga", Some("ru")), None);
        assert_eq!(field(None, "Overgeared", Some("ru")), None);
    }
}
