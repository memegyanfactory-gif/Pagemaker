//! Language tags (BCP 47) → hyphenation patterns and number conventions (TYPO-04).

use hypher::Lang;

/// Languages with hyphenation patterns built in, as (tag, English name), sorted by
/// name — for a language dropdown.
pub const HYPHENATION_LANGUAGES: &[(&str, &str)] = &[
    ("ca", "Catalan"),
    ("hr", "Croatian"),
    ("cs", "Czech"),
    ("da", "Danish"),
    ("nl", "Dutch"),
    ("en", "English"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("de", "German"),
    ("el", "Greek"),
    ("hu", "Hungarian"),
    ("it", "Italian"),
    ("nb", "Norwegian"),
    ("pl", "Polish"),
    ("pt", "Portuguese"),
    ("ru", "Russian"),
    ("sk", "Slovak"),
    ("sl", "Slovenian"),
    ("es", "Spanish"),
    ("sv", "Swedish"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
];

/// The primary language subtag, lower-case: "de-CH" → "de", "" → "en".
pub fn primary(tag: &str) -> String {
    let p = tag
        .trim()
        .split(['-', '_'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if p.is_empty() {
        "en".to_string()
    } else {
        p
    }
}

/// Hyphenation patterns and minimum letters (before, after) a break for a tag;
/// `None` when the language has no patterns (the paragraph is not hyphenated).
pub(crate) fn hyphenation(tag: &str) -> Option<(Lang, usize, usize)> {
    let p = primary(tag);
    let code: [u8; 2] = match p.as_str() {
        // Norwegian Bokmål/Nynorsk and the macro-language share one pattern set.
        "no" | "nn" | "nb" => *b"nb",
        s if s.len() == 2 => s.as_bytes().try_into().ok()?,
        _ => return None,
    };
    if !HYPHENATION_LANGUAGES
        .iter()
        .any(|(t, _)| t.as_bytes() == code)
    {
        return None;
    }
    let lang = Lang::from_iso(code)?;
    let (l, r) = lang.bounds();
    // House minimum: never fewer than two letters at either end.
    Some((lang, l.max(2), r.max(2)))
}

/// Whether paragraphs in this language can be hyphenated.
pub fn supports_hyphenation(tag: &str) -> bool {
    hyphenation(tag).is_some()
}

/// Decimal separator for a language (decimal tab alignment).
pub fn decimal_separator(tag: &str) -> char {
    match primary(tag).as_str() {
        "de" | "fr" | "es" | "it" | "pt" | "nl" | "sv" | "da" | "nb" | "nn" | "no" | "fi"
        | "pl" | "cs" | "sk" | "sl" | "hr" | "hu" | "ru" | "uk" | "tr" | "el" | "ca" | "ro"
        | "bg" | "sr" | "lt" | "lv" | "et" | "is" | "id" | "vi" | "be" | "gl" => ',',
        _ => '.',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_resolve() {
        assert_eq!(primary("de-CH"), "de");
        assert_eq!(primary("pt_BR"), "pt");
        assert_eq!(primary(""), "en");
        assert_eq!(hyphenation("en-US").unwrap().0, Lang::English);
        assert_eq!(hyphenation("EN").unwrap().0, Lang::English);
        assert_eq!(hyphenation("").unwrap().0, Lang::English);
        assert_eq!(hyphenation("nb-NO").unwrap().0, Lang::Norwegian);
        assert_eq!(hyphenation("nn").unwrap().0, Lang::Norwegian);
        assert_eq!(hyphenation("el").unwrap().0, Lang::Greek);
        assert!(hyphenation("ja").is_none());
        assert!(hyphenation("zh-Hant").is_none());
        assert!(hyphenation("eng").is_none());
        // Every listed language really has patterns compiled in.
        for (t, _) in HYPHENATION_LANGUAGES {
            assert!(supports_hyphenation(t), "{t}");
        }
        // Greek allows 1-letter fragments; the house minimum keeps 2.
        let (_, l, r) = hyphenation("el").unwrap();
        assert!(l >= 2 && r >= 2);
        assert_eq!(decimal_separator("de-DE"), ',');
        assert_eq!(decimal_separator("en-GB"), '.');
    }
}
