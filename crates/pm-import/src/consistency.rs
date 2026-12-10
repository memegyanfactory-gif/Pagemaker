//! Consistency checks (MAN-16, rules version): the same word written more than
//! one way — hyphenated or closed up ("e-mail" / "email"), British and
//! American spellings ("colour" / "color", "realise" / "realize"), or
//! capitalised differently mid-sentence ("Internet" / "internet"). Nothing is
//! changed until the user picks a form; then every other form is replaced in
//! place, keeping formatting.

use std::collections::BTreeMap;

use pm_model::doc::{Document, Role};
use pm_model::edit::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VariantKind {
    Hyphenation,
    Spelling,
    Capitals,
    /// A name spelt two ways ("Katherine" / "Catherine"), found by the AI (MAN-16).
    Names,
    /// A number or unit written two ways ("twenty-one" / "21", "per cent" / "%").
    Numbers,
}

impl VariantKind {
    pub fn label(self) -> &'static str {
        match self {
            VariantKind::Hyphenation => "hyphenation",
            VariantKind::Spelling => "spelling",
            VariantKind::Capitals => "capitals",
            VariantKind::Names => "names",
            VariantKind::Numbers => "numbers",
        }
    }

    pub fn from_label(s: &str) -> Option<VariantKind> {
        [
            VariantKind::Hyphenation,
            VariantKind::Spelling,
            VariantKind::Capitals,
            VariantKind::Names,
            VariantKind::Numbers,
        ]
        .into_iter()
        .find(|k| k.label() == s)
    }

    /// Forms are matched exactly (case and all), not loosely.
    fn exact(self) -> bool {
        matches!(
            self,
            VariantKind::Capitals | VariantKind::Names | VariantKind::Numbers
        )
    }
}

/// One word written several ways, most frequent form first.
#[derive(Debug, Clone, PartialEq)]
pub struct Variant {
    pub kind: VariantKind,
    pub forms: Vec<(String, usize)>,
}

impl Variant {
    pub fn line(&self) -> String {
        let what = self.kind.label();
        let forms = self
            .forms
            .iter()
            .map(|(f, n)| format!("\u{201c}{f}\u{201d} ×{n}"))
            .collect::<Vec<_>>()
            .join(" / ");
        format!("{forms} ({what})")
    }
}

/// Words with their position flag: true when the word starts a sentence.
fn words(text: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut sentence_start = true;
    let mut start_of_cur = true;
    let flush = |cur: &mut String, out: &mut Vec<(String, bool)>, s: bool| {
        let w = cur.trim_matches(|c| c == '-' || c == '\'' || c == '\u{2019}');
        if !w.is_empty() {
            out.push((w.to_string(), s));
        }
        cur.clear();
    };
    for c in text.chars() {
        if c.is_alphanumeric() || c == '-' || c == '\'' || c == '\u{2019}' {
            if cur.is_empty() {
                start_of_cur = sentence_start;
                sentence_start = false;
            }
            cur.push(c);
        } else {
            flush(&mut cur, &mut out, start_of_cur);
            if matches!(c, '.' | '!' | '?' | '\u{201c}' | '"' | ':' | '\u{2014}') {
                sentence_start = true;
            }
        }
    }
    flush(&mut cur, &mut out, start_of_cur);
    out
}

/// British → American pairs checked as whole words (lowercase stems).
fn us_form(w: &str) -> Option<String> {
    const OUR: [&str; 12] = [
        "colour",
        "favour",
        "honour",
        "humour",
        "labour",
        "neighbour",
        "harbour",
        "flavour",
        "behaviour",
        "rumour",
        "armour",
        "vapour",
    ];
    for b in OUR {
        if let Some(rest) = w.strip_prefix(b) {
            if matches!(
                rest,
                "" | "s" | "ed" | "ing" | "ful" | "ite" | "ites" | "hood" | "ly"
            ) {
                return Some(format!("{}{}{rest}", &b[..b.len() - 2], "r"));
            }
        }
    }
    for (b, a) in [
        ("centre", "center"),
        ("centres", "centers"),
        ("theatre", "theater"),
        ("metre", "meter"),
        ("grey", "gray"),
        ("travelled", "traveled"),
        ("travelling", "traveling"),
        ("cancelled", "canceled"),
        ("towards", "toward"),
        ("catalogue", "catalog"),
        ("defence", "defense"),
        ("licence", "license"),
        ("judgement", "judgment"),
    ] {
        if w == b {
            return Some(a.to_string());
        }
    }
    for (b, a) in [
        ("ise", "ize"),
        ("ised", "ized"),
        ("ising", "izing"),
        ("isation", "ization"),
        ("yse", "yze"),
        ("ysed", "yzed"),
    ] {
        if let Some(stem) = w.strip_suffix(b) {
            if stem.len() >= 3 {
                return Some(format!("{stem}{a}"));
            }
        }
    }
    None
}

/// Find inconsistently written words in the visible body text.
pub fn check(doc: &Document) -> Vec<Variant> {
    // lowercase form → count, and form-as-written (mid-sentence) → count.
    let mut lower: BTreeMap<String, usize> = BTreeMap::new();
    let mut cased: BTreeMap<String, usize> = BTreeMap::new();
    for b in doc.stories.iter().flat_map(|s| s.blocks.iter()) {
        if b.hidden || matches!(b.role, Role::Code | Role::Table | Role::SceneBreak) {
            continue;
        }
        for (w, starts) in words(&b.text()) {
            *lower.entry(w.to_lowercase()).or_default() += 1;
            if !starts && !b.role.is_heading() {
                *cased.entry(w).or_default() += 1;
            }
        }
    }
    let mut out = Vec::new();
    let sort = |mut v: Vec<(String, usize)>| {
        v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        v
    };
    // Hyphenation: "e-mail" vs "email".
    for (w, &n) in &lower {
        if !w.contains('-') {
            continue;
        }
        let closed = w.replace('-', "");
        if let Some(&m) = lower.get(&closed) {
            if closed.chars().count() >= 4 {
                out.push(Variant {
                    kind: VariantKind::Hyphenation,
                    forms: sort(vec![(w.clone(), n), (closed, m)]),
                });
            }
        }
    }
    // Spelling: British vs American.
    for (w, &n) in &lower {
        if let Some(us) = us_form(w) {
            if let Some(&m) = lower.get(&us) {
                out.push(Variant {
                    kind: VariantKind::Spelling,
                    forms: sort(vec![(w.clone(), n), (us, m)]),
                });
            }
        }
    }
    // Capitals mid-sentence: "Internet" vs "internet" (both at least twice).
    for (w, &n) in &cased {
        let first = w.chars().next().unwrap_or(' ');
        if !first.is_uppercase() || w.chars().skip(1).any(|c| c.is_uppercase()) {
            continue;
        }
        let low = w.to_lowercase();
        if let Some(&m) = cased.get(&low) {
            if n >= 2 && m >= 2 && low.chars().count() >= 4 {
                out.push(Variant {
                    kind: VariantKind::Capitals,
                    forms: sort(vec![(w.clone(), n), (low, m)]),
                });
            }
        }
    }
    out
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '-' || c == '\'' || c == '\u{2019}'
}

/// After a match, an apostrophe ends the word ("Catherine's" holds
/// "Catherine"); letters, digits and hyphens continue it.
fn continues_word(c: char) -> bool {
    c.is_alphanumeric() || c == '-'
}

/// Replace whole-word `from` with `to` in `s`, matching case loosely: an
/// initial capital is kept (sentence starts), unless the check is about
/// capitals, where the exact form is replaced.
fn replace_word(s: &str, from: &str, to: &str, exact: bool) -> String {
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let lower = s.to_lowercase();
    let (hay, needle) = if exact || lower.len() != s.len() {
        (s.to_string(), from.to_string())
    } else {
        (lower, from.to_lowercase())
    };
    while let Some(k) = hay[i..].find(&needle) {
        let a = i + k;
        let e = a + needle.len();
        let before = s[..a].chars().next_back();
        let after = s[e..].chars().next();
        if before.is_some_and(is_word_char) || after.is_some_and(continues_word) {
            out.push_str(&s[i..e]);
            i = e;
            continue;
        }
        out.push_str(&s[i..a]);
        let orig = &s[a..e];
        let cap = !exact && orig.chars().next().is_some_and(|c| c.is_uppercase());
        if cap {
            let mut c = to.chars();
            if let Some(f) = c.next() {
                out.extend(f.to_uppercase());
                out.push_str(c.as_str());
            }
        } else {
            out.push_str(to);
        }
        i = e;
    }
    out.push_str(&s[i..]);
    out
}

/// Where the forms of `v` other than `keep` appear: (block, start, end) byte
/// ranges, at most `limit` (marks on the page, MAN-52).
pub fn occurrences(
    doc: &Document,
    v: &Variant,
    keep: &str,
    limit: usize,
) -> Vec<(pm_model::doc::BlockId, usize, usize)> {
    let mut out = Vec::new();
    let exact = v.kind.exact();
    for b in doc.stories.iter().flat_map(|s| s.blocks.iter()) {
        if b.hidden || matches!(b.role, Role::Code | Role::Table | Role::SceneBreak) {
            continue;
        }
        let text = b.text();
        let hay = if exact || text.to_lowercase().len() != text.len() {
            text.clone()
        } else {
            text.to_lowercase()
        };
        for (f, _) in &v.forms {
            if f == keep {
                continue;
            }
            let needle = if exact { f.clone() } else { f.to_lowercase() };
            for (a, _) in hay.match_indices(&needle) {
                let e = a + needle.len();
                let before = text[..a].chars().next_back();
                let after = text[e..].chars().next();
                if before.is_some_and(is_word_char) || after.is_some_and(continues_word) {
                    continue;
                }
                out.push((b.id, a, e));
                if out.len() >= limit {
                    return out;
                }
            }
        }
    }
    out
}

/// Use `keep` for every form of `v` (one undo step).
pub fn unify(doc: &Document, v: &Variant, keep: &str) -> Command {
    let exact = v.kind.exact();
    let mut cmds = Vec::new();
    for b in doc.stories.iter().flat_map(|s| s.blocks.iter()) {
        if matches!(b.role, Role::Code | Role::Table) {
            continue;
        }
        if v.kind == VariantKind::Capitals && b.role.is_heading() {
            continue;
        }
        let mut runs = b.runs.clone();
        let mut changed = false;
        for r in &mut runs {
            if r.note.is_some() || r.emphasis.code || r.link.is_some() {
                continue;
            }
            let mut t = r.text.clone();
            for (f, _) in &v.forms {
                if f != keep {
                    t = if v.kind == VariantKind::Capitals {
                        replace_mid_sentence(&t, f, keep)
                    } else {
                        replace_word(&t, f, keep, exact)
                    };
                }
            }
            if t != r.text {
                r.text = t;
                changed = true;
            }
        }
        if changed {
            cmds.push(Command::SetRuns { block: b.id, runs });
        }
    }
    Command::Batch(cmds)
}

/// Capitals: replace exact `from` only where it is not starting a sentence.
fn replace_mid_sentence(s: &str, from: &str, to: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while let Some(k) = s[i..].find(from) {
        let a = i + k;
        let e = a + from.len();
        let before = s[..a].chars().next_back();
        let after = s[e..].chars().next();
        let prev_sig = s[..a].trim_end().chars().next_back();
        let starts = prev_sig
            .is_none_or(|c| matches!(c, '.' | '!' | '?' | '\u{201c}' | '"' | ':' | '\u{2014}'));
        if before.is_some_and(is_word_char) || after.is_some_and(continues_word) || starts {
            out.push_str(&s[i..e]);
        } else {
            out.push_str(&s[i..a]);
            out.push_str(to);
        }
        i = e;
    }
    out.push_str(&s[i..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_model::doc::{Run, StyleSheet};
    use pm_model::page::{find_preset, PageSetup};
    use pm_model::units::Pt;

    fn doc(paras: &[&str]) -> Document {
        let mut d = Document::new(
            PageSetup::for_preset(&find_preset("A5").unwrap()),
            StyleSheet::book(Pt(10.0)),
        );
        let s = d.add_story();
        for p in paras {
            d.push_block(s, Role::Paragraph, vec![Run::plain(*p)]);
        }
        d
    }

    #[test]
    fn finds_and_unifies_variants() {
        let mut d = doc(&[
            "She sent an e-mail. Email was new then, and every email mattered.",
            "The colour of the sky; the color of the sea. They organised it.",
            "He used the Internet daily, the Internet was slow, but the internet was there and the internet was free.",
            "Organized people never organize twice.",
        ]);
        let v = check(&d);
        let kinds: Vec<VariantKind> = v.iter().map(|x| x.kind).collect();
        assert!(kinds.contains(&VariantKind::Hyphenation), "{v:?}");
        assert!(kinds.contains(&VariantKind::Spelling));
        assert!(kinds.contains(&VariantKind::Capitals));
        let hy = v
            .iter()
            .find(|x| x.kind == VariantKind::Hyphenation)
            .unwrap();
        assert_eq!(hy.forms[0].0, "email", "majority first");
        unify(&d, hy, "email").apply(&mut d).unwrap();
        assert_eq!(
            d.stories[0].blocks[0].text(),
            "She sent an email. Email was new then, and every email mattered."
        );
        let colour = v
            .iter()
            .find(|x| x.forms.iter().any(|(f, _)| f == "colour"))
            .unwrap();
        unify(&d, colour, "colour").apply(&mut d).unwrap();
        assert!(d.stories[0].blocks[1]
            .text()
            .contains("the colour of the sea"));
        let caps = v.iter().find(|x| x.kind == VariantKind::Capitals).unwrap();
        unify(&d, caps, "internet").apply(&mut d).unwrap();
        assert!(!d.stories[0].blocks[2].text().contains("Internet"));
        // Nothing to report in clean text.
        assert!(check(&doc(&["A calm, ordinary sentence. Another one."])).is_empty());
    }

    #[test]
    fn names_and_numbers_are_replaced_exactly() {
        let mut d = doc(&[
            "Katherine met Catherine's brother. Katherine laughed.",
            "It cost twenty-one pounds, or 21 pounds; 210 is more.",
        ]);
        let names = Variant {
            kind: VariantKind::Names,
            forms: vec![("Katherine".into(), 2), ("Catherine".into(), 1)],
        };
        let hits = occurrences(&d, &names, "Katherine", 10);
        assert_eq!(hits.len(), 1);
        unify(&d, &names, "Katherine").apply(&mut d).unwrap();
        assert_eq!(
            d.stories[0].blocks[0].text(),
            "Katherine met Katherine's brother. Katherine laughed."
        );
        let nums = Variant {
            kind: VariantKind::Numbers,
            forms: vec![("21".into(), 1), ("twenty-one".into(), 1)],
        };
        assert_eq!(
            occurrences(&d, &nums, "twenty-one", 10).len(),
            1,
            "210 is not 21"
        );
        unify(&d, &nums, "twenty-one").apply(&mut d).unwrap();
        assert_eq!(
            d.stories[0].blocks[1].text(),
            "It cost twenty-one pounds, or twenty-one pounds; 210 is more."
        );
        assert_eq!(VariantKind::from_label("names"), Some(VariantKind::Names));
    }

    #[test]
    fn sentence_start_capitals_are_not_variants() {
        let d = doc(&["Rain fell. The rain stopped. Rain again, then rain."]);
        assert!(check(&d).is_empty());
    }
}
