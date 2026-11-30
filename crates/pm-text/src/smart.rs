//! Smart punctuation (TYPO-05): typewriter quotes, dashes and dots to their
//! typographic forms, language-aware. Pure; the app applies it on import (opt-in)
//! and while typing.

use crate::lang::primary;

/// Quote characters of a language.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Quotes {
    d_open: char,
    d_close: char,
    s_open: char,
    s_close: char,
    /// Space set inside double quotes (French « … »).
    inner_space: Option<char>,
}

const NBSP: char = '\u{a0}';
const NNBSP: char = '\u{202f}';
const APOS: char = '\u{2019}';

fn quotes_for(tag: &str) -> Quotes {
    let q = |d_open, d_close, s_open, s_close| Quotes {
        d_open,
        d_close,
        s_open,
        s_close,
        inner_space: None,
    };
    let region = tag
        .split(['-', '_'])
        .nth(1)
        .unwrap_or("")
        .to_ascii_uppercase();
    match primary(tag).as_str() {
        "de" if region == "CH" || region == "LI" => q('«', '»', '‹', '›'),
        "de" | "cs" | "sk" | "sl" | "da" | "is" | "lt" | "bg" | "et" => q('„', '“', '‚', '‘'),
        "fr" => Quotes {
            inner_space: Some(NNBSP),
            ..q('«', '»', '“', '”')
        },
        "ru" | "uk" | "be" => q('«', '»', '„', '“'),
        "pt" if region == "BR" => q('“', '”', '‘', '’'),
        "es" | "it" | "pt" | "ca" | "el" | "nb" | "nn" | "no" => q('«', '»', '“', '”'),
        "pl" | "hu" | "ro" | "hr" => q('„', '”', '‚', '’'),
        "sv" | "fi" => q('”', '”', '’', '’'),
        _ => q('“', '”', '‘', '’'),
    }
}

/// Units that take a no-break space after a number.
const UNITS: &[&str] = &[
    "nm", "µm", "μm", "mm", "cm", "dm", "m", "km", "mg", "g", "kg", "t", "ml", "cl", "dl", "l",
    "L", "ms", "s", "min", "h", "Hz", "kHz", "MHz", "GHz", "kB", "KB", "MB", "GB", "TB", "W", "kW",
    "MW", "kWh", "V", "mV", "mA", "°", "°C", "°F", "K", "pt", "px", "%", "‰", "€", "£", "¥", "ha",
    "m²", "m³", "cm²", "cm³", "km²", "m/s", "km/h", "mph", "kph", "lb", "lbs", "oz", "ft", "yd",
    "mi", "Pa", "kPa", "hPa", "bar", "dB", "kcal", "cal", "J", "kJ", "mol", "pp", "pp.", "ppm",
];

/// English words that start with an apostrophe (elision), lower-case.
const EN_ELISIONS: &[&str] = &["tis", "twas", "em", "cause", "til", "bout"];

fn is_space(c: char) -> bool {
    c.is_whitespace()
}

/// Replace straight quotes, `--`, `---` and `...` with their typographic forms,
/// and put a no-break space between a number and a following unit.
///
/// * Quotes follow `language` (BCP 47): “…” ‘…’ for English, „…“ ‚…‘ for
///   German, « … » with narrow no-break spaces for French, and so on.
/// * Apostrophes (don’t, ’90s, rock ’n’ roll) become ’.
/// * A quote right after a digit with no quote open is a prime (5′ 10″).
/// * French also gets a narrow no-break space before ; ! ? and a no-break space
///   before : when the text has a space there.
///
/// Text that is already curly is left as it is (the function is idempotent).
pub fn smart_punctuation(text: &str, language: &str) -> String {
    let q = quotes_for(language);
    let lang = primary(language);
    let french = lang == "fr";
    let english = lang == "en";
    let cs: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() + 8);
    let mut d_depth = 0usize;
    let mut s_depth = 0usize;
    let opens = |c: char| {
        is_space(c)
            || "([{<\u{2014}\u{2013}-/".contains(c)
            || c == q.d_open
            || c == q.s_open
            || c == NNBSP
    };

    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        let prev = out.chars().next_back();
        let next = cs.get(i + 1).copied();
        let open_ctx = prev.is_none_or(opens);
        match c {
            '-' => {
                let n = cs[i..].iter().take_while(|&&x| x == '-').count();
                match n {
                    2 => out.push('\u{2013}'),
                    3 => out.push('\u{2014}'),
                    _ => out.extend(std::iter::repeat_n('-', n)),
                }
                i += n;
                continue;
            }
            '.' => {
                let n = cs[i..].iter().take_while(|&&x| x == '.').count();
                if n >= 3 {
                    out.push('\u{2026}');
                    out.extend(std::iter::repeat_n('.', n - 3));
                } else {
                    out.extend(std::iter::repeat_n('.', n));
                }
                i += n;
                continue;
            }
            '"' => {
                if prev.is_some_and(|p| p.is_ascii_digit()) && d_depth == 0 {
                    out.push('\u{2033}');
                } else if open_ctx
                    && (next.is_some_and(|n| !is_space(n))
                        // French « Bonjour » typed with spaces inside the quotes.
                        || (q.inner_space.is_some()
                            && d_depth == 0
                            && cs[i + 1..].iter().any(|c| !is_space(*c))))
                {
                    out.push(q.d_open);
                    d_depth += 1;
                    if let Some(sp) = q.inner_space {
                        out.push(sp);
                        while cs.get(i + 1).is_some_and(|&n| n == ' ') {
                            i += 1;
                        }
                    }
                } else {
                    if let Some(sp) = q.inner_space {
                        while out.ends_with(' ') {
                            out.pop();
                        }
                        if !out.ends_with(sp) {
                            out.push(sp);
                        }
                    }
                    out.push(q.d_close);
                    d_depth = d_depth.saturating_sub(1);
                }
            }
            '\'' => {
                let letter = |c: Option<char>| c.is_some_and(char::is_alphabetic);
                let digit = |k: usize| cs.get(k).is_some_and(|c| c.is_ascii_digit());
                // Word that follows, for decades and elisions.
                let word: String = cs[i + 1..]
                    .iter()
                    .take_while(|c| c.is_alphabetic())
                    .collect::<String>()
                    .to_lowercase();
                if letter(prev) && (letter(next) || next.is_some_and(|n| n.is_ascii_digit())) {
                    // Inside a word: don't, l'homme.
                    out.push(APOS);
                } else if open_ctx && digit(i + 1) && digit(i + 2) && !digit(i + 3) {
                    // Decades and years: '90s, '05.
                    out.push(APOS);
                } else if open_ctx && english && word == "n" && cs.get(i + 2) == Some(&'\'') {
                    // rock 'n' roll: both marks are apostrophes.
                    out.push(APOS);
                    out.push(cs[i + 1]);
                    out.push(APOS);
                    i += 3;
                    continue;
                } else if open_ctx && english && EN_ELISIONS.contains(&word.as_str()) {
                    out.push(APOS);
                } else if open_ctx && next.is_some_and(|n| !is_space(n)) {
                    out.push(q.s_open);
                    s_depth += 1;
                } else if prev.is_some_and(|p| p.is_ascii_digit()) && s_depth == 0 {
                    out.push('\u{2032}');
                } else if s_depth > 0 {
                    out.push(q.s_close);
                    s_depth -= 1;
                } else {
                    // Plural possessive or elision at a word end: the boys', Hans'.
                    out.push(APOS);
                }
            }
            ' ' => {
                if prev.is_some_and(|p| p.is_ascii_digit()) && unit_follows(&cs[i + 1..]) {
                    out.push(NBSP);
                } else if french && next.is_some_and(|n| matches!(n, ';' | '!' | '?')) {
                    out.push(NNBSP);
                } else if french
                    && next == Some(':')
                    && cs.get(i + 2).is_none_or(|c| !c.is_ascii_alphanumeric())
                {
                    out.push(NBSP);
                } else {
                    out.push(' ');
                }
            }
            _ => out.push(c),
        }
        i += 1;
    }
    out
}

/// Whether the text starts with a unit followed by a word boundary.
fn unit_follows(rest: &[char]) -> bool {
    let token: String = rest
        .iter()
        .take_while(|c| !is_space(**c) && !",;:!?)]}\"'\u{2019}\u{201d}\u{2026}".contains(**c))
        .collect();
    let token = token.strip_suffix('.').unwrap_or(&token);
    !token.is_empty() && UNITS.contains(&token)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn en(s: &str) -> String {
        smart_punctuation(s, "en")
    }

    #[test]
    fn english_quotes() {
        assert_eq!(en(r#""Hello," she said."#), "“Hello,” she said.");
        assert_eq!(en("'single' quotes"), "‘single’ quotes");
        assert_eq!(
            en(r#"He said "it's 'fine'" today"#),
            "He said “it’s ‘fine’” today"
        );
        assert_eq!(en(r#"("quoted")"#), "(“quoted”)");
        assert_eq!(en(r#"["a"] {'b'}"#), "[“a”] {‘b’}");
        assert_eq!(en(r#"word—"quote""#), "word—“quote”");
        assert_eq!(en(r#""Line one"#), "“Line one");
        assert_eq!(en(r#"end of quote." Next"#), "end of quote.” Next");
        assert_eq!(en(r#""'Nested,' he said""#), "“‘Nested,’ he said”");
    }

    #[test]
    fn apostrophes() {
        assert_eq!(en("don't can't it's"), "don’t can’t it’s");
        assert_eq!(en("the '90s and '05"), "the ’90s and ’05");
        assert_eq!(en("in the '60s."), "in the ’60s.");
        assert_eq!(en("rock 'n' roll"), "rock ’n’ roll");
        assert_eq!(en("'Tis the season"), "’Tis the season");
        assert_eq!(en("the boys' toys"), "the boys’ toys");
        assert_eq!(en("James' book"), "James’ book");
        // Quote then decade inside a quotation.
        assert_eq!(en(r#""the '80s""#), "“the ’80s”");
        // A quoted year-like number is still a quotation when it closes.
        assert_eq!(en("'1984' by Orwell"), "‘1984’ by Orwell");
    }

    #[test]
    fn primes_after_digits() {
        assert_eq!(en(r#"He is 5'10" tall"#), "He is 5′10″ tall");
        // Inside an open quotation a quote after a digit closes it.
        assert_eq!(en(r#""Route 66" sign"#), "“Route 66” sign");
    }

    #[test]
    fn dashes_and_ellipsis() {
        assert_eq!(en("pages 10--20"), "pages 10–20");
        assert_eq!(en("wait---what"), "wait—what");
        assert_eq!(en("a - b"), "a - b");
        assert_eq!(en("----"), "----");
        assert_eq!(en("And so..."), "And so…");
        assert_eq!(en("Really...."), "Really….");
        assert_eq!(en("a.b.."), "a.b..");
    }

    #[test]
    fn units_get_no_break_spaces() {
        assert_eq!(en("10 mm wide"), "10\u{a0}mm wide");
        assert_eq!(en("5 kg, 20 %."), "5\u{a0}kg, 20\u{a0}%.");
        assert_eq!(en("at 30 km/h"), "at 30\u{a0}km/h");
        assert_eq!(en("21 °C"), "21\u{a0}°C");
        // Not units: ordinary words after numbers.
        assert_eq!(en("5 men and 3 mice"), "5 men and 3 mice");
        assert_eq!(en("chapter 5 in the book"), "chapter 5 in the book");
        assert_eq!(en("We had 2 m."), "We had 2\u{a0}m.");
    }

    #[test]
    fn german_quotes() {
        let de = |s: &str| smart_punctuation(s, "de-DE");
        assert_eq!(
            de(r#"Er sagte "Hallo" und 'tschüss'."#),
            "Er sagte „Hallo“ und ‚tschüss‘."
        );
        assert_eq!(de("Geht's gut?"), "Geht’s gut?");
        let ch = smart_punctuation(r#""Grüezi""#, "de-CH");
        assert_eq!(ch, "«Grüezi»");
    }

    #[test]
    fn french_quotes_and_spacing() {
        let fr = |s: &str| smart_punctuation(s, "fr");
        assert_eq!(fr(r#""Bonjour""#), "«\u{202f}Bonjour\u{202f}»");
        assert_eq!(fr(r#"" Bonjour ""#), "«\u{202f}Bonjour\u{202f}»");
        assert_eq!(fr("Quoi ? Oui !"), "Quoi\u{202f}? Oui\u{202f}!");
        assert_eq!(fr("Note : voici"), "Note\u{a0}: voici");
        assert_eq!(fr("l'homme"), "l’homme");
    }

    #[test]
    fn other_languages() {
        assert_eq!(smart_punctuation(r#""Hola""#, "es"), "«Hola»");
        assert_eq!(smart_punctuation(r#""Привет""#, "ru"), "«Привет»");
        assert_eq!(smart_punctuation(r#""Cześć""#, "pl"), "„Cześć”");
        assert_eq!(smart_punctuation(r#""Hej""#, "sv"), "”Hej”");
        assert_eq!(smart_punctuation(r#""Hallo""#, "nl"), "“Hallo”");
        assert_eq!(smart_punctuation(r#""Olá""#, "pt-BR"), "“Olá”");
        assert_eq!(smart_punctuation(r#""x""#, ""), "“x”");
    }

    #[test]
    fn idempotent_and_safe() {
        let once = en(r#"She said "don't"... 10--20 5 kg"#);
        assert_eq!(en(&once), once);
        assert_eq!(en(""), "");
        assert_eq!(en("'"), "’");
        assert_eq!(en("\""), "”");
        assert_eq!(en("plain text"), "plain text");
    }
}
