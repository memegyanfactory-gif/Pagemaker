//! Rule-based manuscript understanding (MAN-17): the offline part of the
//! manuscript autopilot. Works on any imported document and returns one
//! undoable command plus a human-readable list of findings.
//!
//! - scene breaks (`***`, `* * *`, `#`, `~`, `⁂`…) → [`Role::SceneBreak`]
//! - "Chapter 7", "CHAPTER SEVEN", "Part Two" lines → headings
//! - front matter (dedication, contents, preface…) and back matter
//!   (acknowledgements, about the author, glossary…) → sections
//! - editorial markers (`[TK]`, `[insert figure]`, "NOTE TO EDITOR") → hidden
//!
//! The AI pass (pm-ai) refines this; nothing here rewrites the author's text.

use pm_model::doc::{Block, Document, Numbering, Role, Section, SectionKind};
use pm_model::edit::Command;

/// What the rules found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Findings {
    /// Book title from the opening line.
    pub title: Option<String>,
    pub scene_breaks: usize,
    pub chapters: usize,
    pub parts: usize,
    pub front_matter: Vec<String>,
    pub back_matter: Vec<String>,
    pub editorial: Vec<String>,
}

impl Findings {
    /// Lines for the manuscript report.
    pub fn lines(&self) -> Vec<String> {
        let mut v = Vec::new();
        if let Some(t) = &self.title {
            v.push(format!("Title: {t}"));
        }
        if self.parts > 0 {
            v.push(format!("{} parts", self.parts));
        }
        if self.chapters > 0 {
            v.push(format!("{} chapter headings", self.chapters));
        }
        if self.scene_breaks > 0 {
            v.push(format!(
                "{} scene breaks set as ornaments",
                self.scene_breaks
            ));
        }
        if !self.front_matter.is_empty() {
            v.push(format!("Front matter: {}", self.front_matter.join(", ")));
        }
        if !self.back_matter.is_empty() {
            v.push(format!("Back matter: {}", self.back_matter.join(", ")));
        }
        if !self.editorial.is_empty() {
            v.push(format!(
                "{} notes to the editor kept out of print",
                self.editorial.len()
            ));
        }
        v
    }
}

const FRONT: [&str; 12] = [
    "dedication",
    "epigraph",
    "contents",
    "table of contents",
    "foreword",
    "preface",
    "copyright",
    "list of illustrations",
    "list of figures",
    "list of tables",
    "abbreviations",
    "note on the text",
];

const BACK: [&str; 14] = [
    "acknowledgements",
    "acknowledgments",
    "about the author",
    "about the authors",
    "glossary",
    "bibliography",
    "references",
    "notes",
    "endnotes",
    "index",
    "appendix",
    "afterword",
    "further reading",
    "credits",
];

const NUMBER_WORDS: [&str; 30] = [
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
    "twenty",
    "thirty",
    "forty",
    "fifty",
    "first",
    "second",
    "third",
    "fourth",
    "fifth",
    "last",
    "final",
];

fn is_scene_break(t: &str) -> bool {
    let t = t.trim();
    !t.is_empty()
        && t.chars().count() <= 12
        && t.chars()
            .all(|c| c.is_whitespace() || "*#~⁂†•·—–-=+o°§".contains(c))
        && t.chars().filter(|c| !c.is_whitespace()).count() >= 1
        && !t.chars().all(|c| c == '-')
        || matches!(t, "***" | "* * *" | "#" | "###" | "~" | "⁂")
}

fn is_number_token(w: &str) -> bool {
    let w = w
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase();
    !w.is_empty()
        && (w.chars().all(|c| c.is_ascii_digit())
            || (w.len() <= 7 && w.chars().all(|c| "ivxlc".contains(c)))
            || NUMBER_WORDS
                .iter()
                .any(|n| w == *n || w.starts_with(&format!("{n}-"))))
}

/// "Chapter 7", "CHAPTER SEVEN: The Storm", "Ch. 12", "7. The Storm" (short).
fn chapter_kind(t: &str) -> Option<bool> {
    let t = t.trim();
    if t.is_empty() || t.chars().count() > 80 || t.ends_with(['.', ',', ';']) && !t.contains(':') {
        return None;
    }
    let mut words = t.split_whitespace();
    let first = words.next()?.to_lowercase();
    let first = first.trim_end_matches([':', '.']);
    let second = words.next().unwrap_or("");
    match first {
        "chapter" | "ch" | "chap" if is_number_token(second) => Some(false),
        "part" | "book" if is_number_token(second) => Some(true),
        _ => None,
    }
}

fn key(t: &str) -> String {
    t.trim()
        .trim_end_matches([':', '.'])
        .to_lowercase()
        .replace('’', "'")
}

fn is_editorial(t: &str) -> bool {
    let u = t.to_uppercase();
    u.contains("[TK")
        || u.contains("[TBD")
        || u.contains("[INSERT")
        || u.contains("NOTE TO EDITOR")
        || u.contains("NOTE TO TYPESETTER")
        || u.contains("[AUTHOR'S NOTE")
        || u.contains("[AUTHOR’S NOTE")
        || u.contains("[[")
        || u.contains("{{")
        || u.trim() == "TK"
}

/// Detect manuscript structure. Returns the command (empty batch when nothing
/// was found) and the findings.
pub fn detect(doc: &Document) -> (Command, Findings) {
    let mut f = Findings::default();
    let mut cmds = Vec::new();
    let Some(story) = doc.stories.first() else {
        return (Command::Batch(cmds), f);
    };
    let has_parts = story
        .blocks
        .iter()
        .any(|b| chapter_kind(&b.text()) == Some(true));
    let chapter_level = if has_parts { 2 } else { 1 };
    let mut first_chapter: Option<usize> = None;
    let mut back_start: Option<usize> = None;
    let mut front_start: Option<usize> = None;
    // Paragraph style for the text under a "Dedication" or "Epigraph" heading.
    let mut under: Option<&'static str> = None;
    for (i, b) in story.blocks.iter().enumerate() {
        let text = b.text();
        let k0 = key(&text);
        let heading_like = b.role.is_heading()
            || (text.chars().count() <= 40
                && (FRONT.contains(&k0.as_str()) || chapter_kind(&text).is_some()));
        if heading_like {
            under = match k0.as_str() {
                "dedication" if first_chapter.is_none() => Some("Dedication"),
                "epigraph" if first_chapter.is_none() => Some("Epigraph"),
                _ => None,
            };
        } else if let Some(st) = under {
            if b.role == Role::Paragraph && b.style.is_none() && !text.trim().is_empty() {
                let mut x = b.clone();
                x.style = Some(st.to_string());
                cmds.push(Command::ReplaceBlock { block: Box::new(x) });
                continue;
            }
        }
        let mut nb: Option<Block> = None;
        let set = |nb: &mut Option<Block>, f: &dyn Fn(&mut Block)| {
            let blk = nb.get_or_insert_with(|| b.clone());
            f(blk);
        };
        // Importers may read "* * *" as a bullet item ("* *") or keep it as text.
        let symbol_only = matches!(
            b.role,
            Role::Paragraph | Role::ListItem { .. } | Role::BlockQuote
        ) && (is_scene_break(&text)
            || (matches!(b.role, Role::ListItem { .. }) && text.trim().is_empty()));
        if symbol_only {
            set(&mut nb, &|x| {
                x.role = Role::SceneBreak;
                x.runs.clear();
            });
            f.scene_breaks += 1;
        } else if matches!(b.role, Role::Paragraph | Role::Heading(_)) {
            match chapter_kind(&text) {
                Some(true) => {
                    set(&mut nb, &|x| x.role = Role::Heading(1));
                    f.parts += 1;
                    first_chapter.get_or_insert(i);
                }
                Some(false) => {
                    set(&mut nb, &|x| x.role = Role::Heading(chapter_level));
                    f.chapters += 1;
                    first_chapter.get_or_insert(i);
                }
                None => {}
            }
            let k = key(&text);
            if text.chars().count() <= 40 {
                if FRONT.contains(&k.as_str()) && first_chapter.is_none() {
                    if !b.role.is_heading() {
                        set(&mut nb, &|x| x.role = Role::Heading(chapter_level));
                    }
                    front_start.get_or_insert(i);
                    f.front_matter.push(text.trim().to_string());
                } else if BACK.contains(&k.as_str()) && first_chapter.is_some() {
                    if !b.role.is_heading() {
                        set(&mut nb, &|x| x.role = Role::Heading(chapter_level));
                    }
                    back_start.get_or_insert(i);
                    f.back_matter.push(text.trim().to_string());
                } else if matches!(k.as_str(), "prologue" | "introduction" | "epilogue")
                    && !b.role.is_heading()
                {
                    set(&mut nb, &|x| x.role = Role::Heading(chapter_level));
                    if k != "epilogue" {
                        first_chapter.get_or_insert(i);
                    }
                }
            }
        }
        if !b.hidden && is_editorial(&text) {
            set(&mut nb, &|x| x.hidden = true);
            f.editorial.push(text.chars().take(60).collect());
        }
        if let Some(x) = nb {
            if &x != b {
                cmds.push(Command::ReplaceBlock { block: Box::new(x) });
            }
        }
    }
    // Title: a short opening line before any front matter or chapter heading.
    if let Some(b0) = story.blocks.first() {
        let t = b0.text();
        let words = t.split_whitespace().count();
        let before_structure =
            first_chapter.is_some_and(|fc| fc > 0) && front_start.is_none_or(|fs| fs > 0);
        if before_structure
            && (1..=10).contains(&words)
            && !t.trim_end().ends_with(['.', ',', ';', ':'])
            && chapter_kind(&t).is_none()
        {
            f.title = Some(t.trim().to_string());
            if b0.role != Role::Heading(1) || (doc.meta.title != t.trim()) {
                let mut x = b0.clone();
                x.role = Role::Heading(1);
                cmds.insert(0, Command::ReplaceBlock { block: Box::new(x) });
                let mut m = doc.meta.clone();
                m.title = t.trim().to_string();
                cmds.insert(1, Command::SetMeta(Box::new(m)));
            }
        }
    }
    // Sections: keep any the document has unless we found structure.
    if first_chapter.is_some() || back_start.is_some() {
        let mut sections = Vec::new();
        if let Some(fc) = first_chapter {
            if fc > 0 || front_start.is_some() {
                sections.push(Section {
                    start: story.blocks[0].id,
                    kind: SectionKind::Front,
                    numbering: Numbering::Roman,
                    restart: true,
                });
            }
            sections.push(Section {
                start: story.blocks[fc].id,
                kind: SectionKind::Body,
                numbering: Numbering::Arabic,
                restart: true,
            });
        }
        if let Some(bs) = back_start {
            sections.push(Section {
                start: story.blocks[bs].id,
                kind: SectionKind::Back,
                numbering: Numbering::Arabic,
                restart: false,
            });
        }
        if sections != doc.sections {
            cmds.push(Command::SetSections(sections));
        }
    }
    (Command::Batch(cmds), f)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_model::doc::{Run, StyleSheet};
    use pm_model::page::{find_preset, PageSetup};
    use pm_model::units::Pt;

    fn doc(lines: &[&str]) -> Document {
        let mut d = Document::new(
            PageSetup::for_preset(&find_preset("A5").unwrap()),
            StyleSheet::book(Pt(10.0)),
        );
        let s = d.add_story();
        for l in lines {
            d.push_block(s, Role::Paragraph, vec![Run::plain(*l)]);
        }
        d
    }

    #[test]
    fn finds_manuscript_structure() {
        let mut d = doc(&[
            "Dedication",
            "For my mother.",
            "Chapter One",
            "It began in the rain.",
            "* * *",
            "Later that night. [TK: check the date]",
            "CHAPTER 2: The Storm",
            "Thunder.",
            "#",
            "Morning came.",
            "Acknowledgements",
            "Thanks to everyone.",
        ]);
        let (cmd, f) = detect(&d);
        assert_eq!(f.chapters, 2);
        assert_eq!(f.scene_breaks, 2);
        assert_eq!(f.front_matter, vec!["Dedication"]);
        assert_eq!(f.back_matter, vec!["Acknowledgements"]);
        assert_eq!(f.editorial.len(), 1);
        let before = d.clone();
        let inv = cmd.apply(&mut d).unwrap();
        let roles: Vec<Role> = d.stories[0].blocks.iter().map(|b| b.role).collect();
        assert_eq!(roles[2], Role::Heading(1));
        assert_eq!(roles[4], Role::SceneBreak);
        assert_eq!(
            d.stories[0].blocks[1].style.as_deref(),
            Some("Dedication"),
            "text under the Dedication heading"
        );
        assert_eq!(d.stories[0].blocks[3].style, None);
        assert_eq!(roles[6], Role::Heading(1));
        assert!(d.stories[0].blocks[5].hidden);
        assert_eq!(d.sections.len(), 3);
        assert_eq!(d.sections[0].numbering, Numbering::Roman);
        // Text is never rewritten (scene-break glyphs aside).
        assert_eq!(d.stories[0].blocks[3].text(), "It began in the rain.");
        inv.apply(&mut d).unwrap();
        assert_eq!(d, before);
        assert!(!f.lines().is_empty());
    }

    #[test]
    fn parts_push_chapters_down_and_prose_is_left_alone() {
        let d = doc(&[
            "Part One",
            "Chapter 1",
            "The chapter of my life began badly, as chapters do.",
            "Part Two",
            "Chapter 2",
            "Prose — with a dash.",
        ]);
        let (_, f) = detect(&d);
        assert_eq!(f.parts, 2);
        assert_eq!(f.chapters, 2);
        let mut d2 = d.clone();
        detect(&d).0.apply(&mut d2).unwrap();
        assert_eq!(d2.stories[0].blocks[1].role, Role::Heading(2));
        assert_eq!(d2.stories[0].blocks[2].role, Role::Paragraph);
        assert_eq!(d2.stories[0].blocks[5].role, Role::Paragraph);
    }
}
