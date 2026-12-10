//! Rule-based manuscript understanding (MAN-17): the offline part of the
//! manuscript autopilot. Works on any imported document and returns one
//! undoable command plus a human-readable list of findings.
//!
//! - scene breaks (`***`, `* * *`, `#`, `~`, `⁂`…) → [`Role::SceneBreak`]
//! - "Chapter 7", "CHAPTER SEVEN", "Part Two" lines → headings
//! - front matter (dedication, contents, preface…) and back matter
//!   (acknowledgements, about the author, glossary…) → sections
//! - editorial markers (`[TK]`, `[insert figure]`, "NOTE TO EDITOR") → hidden
//! - dialogue paragraphs and recipes (ingredients, method) → paragraph styles
//!   "Dialogue", "Ingredients", "Method" (MAN-12)
//!
//! The AI pass (pm-ai) refines this; nothing here rewrites the author's text.

use pm_model::doc::{Block, BlockId, Document, Numbering, Role, Section, SectionKind};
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
    /// Blocks hidden as notes to the editor.
    pub hidden: Vec<BlockId>,
    /// Paragraph styles given by the rules (dialogue, recipes, dedication…).
    pub styled: Vec<(BlockId, String)>,
    /// Recipes found (an ingredient list, with or without a method).
    pub recipes: usize,
    /// Epigraphs opening the book, a chapter or a part (quote and attribution).
    pub epigraphs: usize,
    /// Chapter titles on their own line after a bare chapter number.
    pub subtitles: usize,
    /// Numbered section headings ("1 Introduction", "2.1 Data").
    pub sections: usize,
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
        if self.sections > 0 {
            v.push(format!(
                "{} numbered section heading{}",
                self.sections,
                if self.sections == 1 { "" } else { "s" }
            ));
        }
        if self.subtitles > 0 {
            v.push(format!(
                "{} chapter title{} under the chapter number",
                self.subtitles,
                if self.subtitles == 1 { "" } else { "s" }
            ));
        }
        if self.epigraphs > 0 {
            v.push(format!(
                "{} epigraph{} at chapter openings",
                self.epigraphs,
                if self.epigraphs == 1 { "" } else { "s" }
            ));
        }
        let dialogue = self.count_styled("Dialogue");
        if dialogue > 0 {
            v.push(format!(
                "{dialogue} paragraph{} of dialogue",
                if dialogue == 1 { "" } else { "s" }
            ));
        }
        if self.recipes > 0 {
            v.push(format!(
                "{} recipe{} (ingredients and method styled)",
                self.recipes,
                if self.recipes == 1 { "" } else { "s" }
            ));
        }
        v
    }

    /// Blocks the rules gave paragraph style `name`.
    pub fn count_styled(&self, name: &str) -> usize {
        self.styled.iter().filter(|(_, s)| s == name).count()
    }
}

const FRONT: [&str; 18] = [
    "abstract",
    "also by",
    "half title",
    "title page",
    "author's note",
    "a note on the text",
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

const BACK: [&str; 19] = [
    "discussion questions",
    "reading group guide",
    "postscript",
    "chronology",
    "list of contributors",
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

/// A line that is only a chapter number: "7", "VII", "Seven" (not ordinals).
fn bare_number(t: &str) -> bool {
    let t = t.trim();
    !t.is_empty()
        && t.chars().count() <= 9
        && !t.contains(char::is_whitespace)
        && is_number_token(t)
        && !NUMBER_WORDS[23..]
            .iter()
            .any(|w| t.to_lowercase().starts_with(w))
}

/// An epigraph's attribution line: "— Virginia Woolf", "~ Anon." (short).
fn is_attribution(t: &str) -> bool {
    let t = t.trim();
    let mut cs = t.chars();
    matches!(cs.next(), Some('\u{2014}' | '\u{2013}' | '\u{2015}' | '~'))
        && cs.as_str().trim_start().chars().next().is_some_and(char::is_alphabetic)
        && t.chars().count() <= 90
        // A dialogue dash line ends like a sentence; "— Anon." is short.
        && !t.ends_with(['!', '?'])
        && (!t.ends_with('.') || t.split_whitespace().last().is_some_and(|w| w.len() <= 5))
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

/// A numbered section heading ("1 Introduction", "2.3 Data sources"):
/// its depth (1 for "2", 2 for "2.3"). Short, capitalised, no full stop.
fn section_depth(t: &str) -> Option<usize> {
    let t = t.trim();
    let (num, rest) = t.split_once(char::is_whitespace)?;
    let num = num.trim_end_matches('.');
    let parts: Vec<&str> = num.split('.').collect();
    let ok = !num.is_empty()
        && parts.len() <= 4
        && parts
            .iter()
            .all(|p| (1..=2).contains(&p.len()) && p.chars().all(|c| c.is_ascii_digit()));
    let words = rest.split_whitespace().count();
    (ok && (1..=8).contains(&words)
        && t.chars().count() <= 60
        && !t.ends_with(['.', ',', ';', ':'])
        && rest
            .trim_start()
            .chars()
            .next()
            .is_some_and(char::is_uppercase))
    .then_some(parts.len())
}

/// A chapter's own title on the line after a bare "Chapter 7": short, no
/// closing full stop, starts with a capital, not a sentence of dialogue.
fn is_subtitle(t: &str) -> bool {
    let t = t.trim();
    let words = t.split_whitespace().count();
    (1..=8).contains(&words)
        && t.chars().count() <= 60
        && !t.ends_with(['.', ',', ';', ':'])
        && t.chars().next().is_some_and(char::is_uppercase)
        && !is_dialogue(t)
        && !is_editorial(t)
}

/// A paragraph of spoken dialogue: opens with a quotation mark that closes
/// later in the paragraph, or with a dialogue dash ("— Bonjour, dit-il.").
pub fn is_dialogue(t: &str) -> bool {
    let t = t.trim();
    let mut cs = t.chars();
    let (Some(c0), Some(c1)) = (cs.next(), cs.next()) else {
        return false;
    };
    let rest = &t[c0.len_utf8()..];
    match c0 {
        '"' | '\u{201c}' | '\u{201e}' => {
            c1.is_alphanumeric() && rest.contains(['"', '\u{201d}', '\u{201c}'])
        }
        '\u{ab}' => rest.contains('\u{bb}'),
        '\u{2018}' | '\'' => {
            c1.is_uppercase() && rest[c1.len_utf8()..].contains(['\u{2019}', '\''])
        }
        '\u{2014}' | '\u{2015}' => {
            let r = rest.trim_start();
            r.len() < rest.len() && r.chars().next().is_some_and(char::is_uppercase)
        }
        _ => false,
    }
}

const INGREDIENT_HEADS: [&str; 4] = [
    "ingredients",
    "you will need",
    "you'll need",
    "for the dough",
];
const METHOD_HEADS: [&str; 7] = [
    "method",
    "directions",
    "instructions",
    "preparation",
    "steps",
    "to make",
    "how to make it",
];

/// An ingredient line: short, opens with a quantity ("2 cups flour",
/// "½ tsp salt", "200 g butter"), no closing full stop.
fn is_quantity_line(t: &str) -> bool {
    let t = t.trim();
    let first = t.chars().next();
    t.chars().count() <= 80
        && !t.ends_with('.')
        && t.split_whitespace().count() >= 2
        && first.is_some_and(|c| {
            c.is_ascii_digit() || "\u{bd}\u{bc}\u{be}\u{2153}\u{2154}\u{215b}".contains(c)
        })
}

/// Recipe parts by block index: "Ingredients"/"Method" lines (as `"head"`),
/// ingredient lines and method steps. Returns the parts and the recipe count.
fn recipe_parts(blocks: &[Block]) -> (Vec<(usize, &'static str)>, usize) {
    #[derive(PartialEq, Clone, Copy)]
    enum Mode {
        Off,
        Ingredients,
        Method,
    }
    let mut out = Vec::new();
    let mut mode = Mode::Off;
    let mut recipes = 0;
    let mut i = 0;
    while i < blocks.len() {
        let b = &blocks[i];
        let text = b.text();
        let k = key(&text);
        let short = text.chars().count() <= 30;
        if short && INGREDIENT_HEADS.contains(&k.as_str()) {
            mode = Mode::Ingredients;
            recipes += 1;
            out.push((i, "head"));
        } else if short && mode != Mode::Off && METHOD_HEADS.contains(&k.as_str()) {
            mode = Mode::Method;
            out.push((i, "head"));
        } else if b.role.is_heading() || b.role == Role::SceneBreak || chapter_kind(&text).is_some()
        {
            mode = Mode::Off;
        } else if mode == Mode::Ingredients && b.role == Role::Paragraph && !text.trim().is_empty()
        {
            out.push((i, "Ingredients"));
        } else if mode == Mode::Method && b.role == Role::Paragraph && !text.trim().is_empty() {
            out.push((i, "Method"));
        } else if mode == Mode::Off && b.role == Role::Paragraph && is_quantity_line(&text) {
            // Three or more ingredient lines in a row without a heading.
            let n = blocks[i..]
                .iter()
                .take_while(|x| x.role == Role::Paragraph && is_quantity_line(&x.text()))
                .count();
            if n >= 3 {
                recipes += 1;
                for j in i..i + n {
                    out.push((j, "Ingredients"));
                }
                i += n;
                continue;
            }
        }
        i += 1;
    }
    (out, recipes)
}

/// Detect manuscript structure. Returns the command (empty batch when nothing
/// was found) and the findings.
pub fn detect(doc: &Document) -> (Command, Findings) {
    detect_except(doc, &[])
}

/// [`detect`], leaving the paragraph style and visibility of the blocks in
/// `keep` alone (suggestions the user turned off, MAN-34).
pub fn detect_except(doc: &Document, keep: &[BlockId]) -> (Command, Findings) {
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
    // Chapters numbered by a bare "7" or "VII" line, when there are several.
    let bare_ok = story
        .blocks
        .iter()
        .filter(|b| matches!(b.role, Role::Paragraph | Role::Heading(_)) && bare_number(&b.text()))
        .count()
        >= 2;
    let kind_of =
        |t: &str| chapter_kind(t).or_else(|| (bare_ok && bare_number(t)).then_some(false));
    // Epigraphs opening a chapter or part (MAN-11): up to three short quoted
    // paragraphs right after the heading, closed by an attribution line.
    let mut epigraph: Vec<usize> = Vec::new();
    for (i, b) in story.blocks.iter().enumerate() {
        let t = b.text();
        // The book's title line (i == 0) can carry an epigraph too.
        if !(i == 0 || b.role.is_heading() || kind_of(&t).is_some()) {
            continue;
        }
        let rest = &story.blocks[i + 1..];
        if let Some(a) = rest.iter().take(4).position(|x| is_attribution(&x.text())) {
            let quote = &rest[..a];
            let short = !quote.is_empty()
                && quote.iter().all(|x| {
                    matches!(x.role, Role::Paragraph | Role::BlockQuote)
                        && x.text().chars().count() <= 400
                        && kind_of(&x.text()).is_none()
                })
                && quote
                    .iter()
                    .map(|x| x.text().chars().count())
                    .sum::<usize>()
                    <= 600;
            if short {
                f.epigraphs += 1;
                epigraph.extend(i + 1..=i + 1 + a);
            }
        }
    }
    let (recipe, recipes) = recipe_parts(&story.blocks);
    // Numbered sections count when there are several and they start at 1, 2.
    let numbered: Vec<(usize, String)> = story
        .blocks
        .iter()
        .enumerate()
        .filter(|(i, b)| {
            matches!(b.role, Role::Paragraph | Role::Heading(_))
                && !recipe.iter().any(|(j, _)| j == i)
                && section_depth(&b.text()).is_some()
        })
        .map(|(i, b)| (i, b.text().trim().to_string()))
        .collect();
    let top = |n: &str| {
        numbered
            .iter()
            .any(|(_, t)| t.split_whitespace().next().map(|x| x.trim_end_matches('.')) == Some(n))
    };
    let sections_ok = numbered.len() >= 3 && top("1") && top("2");
    f.recipes = recipes;
    let recipe_at = |i: usize| recipe.iter().find(|(j, _)| *j == i).map(|(_, k)| *k);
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
                && (FRONT.contains(&k0.as_str()) || kind_of(&text).is_some()));
        if heading_like {
            under = match k0.as_str() {
                "dedication" if first_chapter.is_none() => Some("Dedication"),
                "epigraph" if first_chapter.is_none() => Some("Epigraph"),
                _ => None,
            };
        } else if let Some(st) = under {
            if b.role == Role::Paragraph
                && b.style.is_none()
                && !text.trim().is_empty()
                && !keep.contains(&b.id)
            {
                let mut x = b.clone();
                x.style = Some(st.to_string());
                f.styled.push((b.id, st.to_string()));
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
            match kind_of(&text) {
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
                None => {
                    if let Some(depth) = section_depth(&text)
                        .filter(|_| sections_ok && numbered.iter().any(|(j, _)| *j == i))
                    {
                        let level = (chapter_level as usize + depth).min(6) as u8;
                        set(&mut nb, &|x| x.role = Role::Heading(level));
                        f.sections += 1;
                        if depth == 1 {
                            first_chapter.get_or_insert(i);
                        }
                    }
                }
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
                } else if matches!(
                    k.as_str(),
                    "prologue" | "prelude" | "introduction" | "interlude" | "coda" | "epilogue"
                ) && !b.role.is_heading()
                {
                    set(&mut nb, &|x| x.role = Role::Heading(chapter_level));
                    if !matches!(k.as_str(), "epilogue" | "coda" | "interlude") {
                        first_chapter.get_or_insert(i);
                    }
                }
            }
        }
        // Block kinds (MAN-12): epigraphs, recipes, then dialogue.
        let free = b.role == Role::Paragraph
            && b.style.is_none()
            && !keep.contains(&b.id)
            && !is_editorial(&text)
            && nb.is_none();
        let quote_free = b.role == Role::BlockQuote
            && b.style.is_none()
            && !keep.contains(&b.id)
            && nb.is_none();
        // A bare chapter number followed by the chapter's own title line,
        // then the text (MAN-11).
        let after_bare_chapter = i > 0 && {
            let p = &story.blocks[i - 1].text();
            kind_of(p) == Some(false) && p.split_whitespace().count() <= 3
        };
        let text_follows = story.blocks.get(i + 1).is_some_and(|n| {
            let t = n.text();
            let t = t.trim_end();
            kind_of(t).is_none()
                && (t.chars().count() > 60
                    || t.ends_with(['.', '!', '?', '"', '\u{201d}', '\u{2019}']))
        });
        if free && after_bare_chapter && text_follows && is_subtitle(&text) {
            set(&mut nb, &|x| x.style = Some("Chapter subtitle".into()));
            f.styled.push((b.id, "Chapter subtitle".into()));
            f.subtitles += 1;
        } else if epigraph.contains(&i) && (free || quote_free) {
            set(&mut nb, &|x| x.style = Some("Epigraph".into()));
            f.styled.push((b.id, "Epigraph".into()));
        } else {
            match recipe_at(i) {
                Some("head") => {
                    if b.role == Role::Paragraph {
                        let l = (chapter_level + 1).min(6);
                        set(&mut nb, &|x| x.role = Role::Heading(l));
                    }
                }
                Some(kind) if free => {
                    set(&mut nb, &|x| x.style = Some(kind.to_string()));
                    f.styled.push((b.id, kind.to_string()));
                }
                Some(_) => {}
                None if free && is_dialogue(&text) => {
                    set(&mut nb, &|x| x.style = Some("Dialogue".into()));
                    f.styled.push((b.id, "Dialogue".into()));
                }
                None => {}
            }
        }
        if !b.hidden && is_editorial(&text) && !keep.contains(&b.id) {
            set(&mut nb, &|x| x.hidden = true);
            f.editorial.push(text.chars().take(60).collect());
            f.hidden.push(b.id);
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
            && kind_of(&t).is_none()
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
    fn bare_numbers_epigraphs_and_interludes() {
        let d = doc(&[
            "The Salt Road",
            "Also by",
            "Northern Lights",
            "1",
            "\u{201c}All journeys have secret destinations.\u{201d}",
            "\u{2014} Martin Buber",
            "The road ran west.",
            "2",
            "It rained for a week.",
            "Interlude",
            "A pause.",
            "3",
            "I was 7 when we left.",
            "Discussion Questions",
            "Why west?",
        ]);
        let (cmd, f) = detect(&d);
        assert_eq!(f.chapters, 3, "{f:?}");
        assert_eq!(f.epigraphs, 1);
        assert_eq!(f.title.as_deref(), Some("The Salt Road"));
        assert_eq!(f.front_matter, vec!["Also by"]);
        assert_eq!(f.back_matter, vec!["Discussion Questions"]);
        assert!(f.lines().iter().any(|l| l.contains("1 epigraph")));
        let mut d2 = d.clone();
        cmd.apply(&mut d2).unwrap();
        let b = &d2.stories[0].blocks;
        assert_eq!(b[3].role, Role::Heading(1));
        assert_eq!(b[4].style.as_deref(), Some("Epigraph"));
        assert_eq!(b[5].style.as_deref(), Some("Epigraph"));
        assert_eq!(b[6].style, None);
        assert!(b[9].role.is_heading(), "interlude");
        assert_eq!(
            b[12].role,
            Role::Paragraph,
            "a sentence with a number stays prose"
        );
        // One bare number alone is not a chapter.
        let (_, f) = detect(&doc(&["Count", "7", "Seven days passed."]));
        assert_eq!(f.chapters, 0);
    }

    #[test]
    fn numbered_sections_become_headings() {
        let d = doc(&[
            "Measuring Coastal Change",
            "Abstract",
            "We measure how the coast moved over forty years.",
            "1 Introduction",
            "The coast moves.",
            "2 Background",
            "2.1 Earlier work",
            "Others measured it before.",
            "3. Method",
            "We used 2 maps and 12 surveys.",
            "References",
            "Smith, J. (1999). Coasts.",
        ]);
        let (cmd, f) = detect(&d);
        assert_eq!(f.sections, 4, "{f:?}");
        assert_eq!(f.front_matter, vec!["Abstract"]);
        assert_eq!(f.back_matter, vec!["References"]);
        let mut d2 = d.clone();
        cmd.apply(&mut d2).unwrap();
        let b = &d2.stories[0].blocks;
        assert_eq!(b[3].role, Role::Heading(2));
        assert_eq!(b[6].role, Role::Heading(3));
        assert_eq!(b[8].role, Role::Heading(2));
        assert_eq!(
            b[9].role,
            Role::Paragraph,
            "a sentence with numbers stays prose"
        );
        // Two numbered lines alone are not a structure.
        let (_, f) = detect(&doc(&["1 Cup of tea", "2 Biscuits", "Done."]));
        assert_eq!(f.sections, 0);
    }

    #[test]
    fn book_epigraph_and_chapter_subtitles() {
        let d = doc(&[
            "The Salt Road",
            "\u{201c}All journeys have secret destinations.\u{201d}",
            "\u{2014} Martin Buber",
            "Chapter One",
            "The Storm",
            "The road ran west and the rain came on.",
            "Chapter Two",
            "Harbour Lights",
            "It rained for a week.",
            "Chapter 3: The Weir",
            "Rain.",
            "Then the sun.",
        ]);
        let (cmd, f) = detect(&d);
        assert_eq!(f.epigraphs, 1, "epigraph after the title");
        assert_eq!(f.subtitles, 2);
        assert_eq!(
            f.count_styled("Dialogue"),
            0,
            "an attribution is not dialogue"
        );
        let mut d2 = d.clone();
        cmd.apply(&mut d2).unwrap();
        let b = &d2.stories[0].blocks;
        assert_eq!(b[1].style.as_deref(), Some("Epigraph"));
        assert_eq!(b[2].style.as_deref(), Some("Epigraph"));
        assert_eq!(b[4].style.as_deref(), Some("Chapter subtitle"));
        assert_eq!(b[5].style, None);
        assert_eq!(b[7].style.as_deref(), Some("Chapter subtitle"));
        assert_eq!(b[10].style, None, "a titled chapter has no subtitle line");
        assert!(f.lines().iter().any(|l| l.contains("2 chapter titles")));
    }

    #[test]
    fn dialogue_and_recipes_get_paragraph_styles() {
        let d = doc(&[
            "Chapter One",
            "\u{201c}Come in,\u{201d} she said. \u{201c}The kettle is on.\u{201d}",
            "\"Thank you,\" he said.",
            "\u{2014} Bonjour, dit-il.",
            "The room was warm. \"Quotes\" mid-paragraph do not count.",
            "\u{201c}Moby-Dick",
            "Chapter Two",
            "Soda bread",
            "Ingredients",
            "450 g plain flour",
            "1 tsp bicarbonate of soda",
            "400 ml buttermilk",
            "Method",
            "Heat the oven to 200 \u{b0}C.",
            "Mix, shape and bake for 40 minutes.",
            "Chapter Three",
            "2 eggs",
            "100 g sugar",
            "\u{bd} cup milk",
            "Whisk everything together.",
        ]);
        let (cmd, f) = detect(&d);
        assert_eq!(f.count_styled("Dialogue"), 3, "{:?}", f.styled);
        assert_eq!(f.count_styled("Ingredients"), 6);
        assert_eq!(f.count_styled("Method"), 2);
        assert_eq!(f.recipes, 2);
        assert!(f
            .lines()
            .iter()
            .any(|l| l.contains("3 paragraphs of dialogue")));
        assert!(f.lines().iter().any(|l| l.contains("2 recipes")));
        let mut d2 = d.clone();
        let before: Vec<String> = d.stories[0].blocks.iter().map(|b| b.text()).collect();
        cmd.apply(&mut d2).unwrap();
        let b = &d2.stories[0].blocks;
        assert_eq!(b[1].style.as_deref(), Some("Dialogue"));
        assert_eq!(b[4].style, None);
        assert_eq!(b[5].style, None, "an unclosed quote is not dialogue");
        assert!(b[8].role.is_heading() && b[12].role.is_heading());
        assert_eq!(b[9].style.as_deref(), Some("Ingredients"));
        assert_eq!(b[13].style.as_deref(), Some("Method"));
        assert_eq!(b[18].style.as_deref(), Some("Ingredients"));
        assert_eq!(b[19].style, None);
        let after: Vec<String> = b.iter().map(|b| b.text()).collect();
        assert_eq!(before, after, "words unchanged");
        // Blocks the user turned off are left alone.
        let (_, f2) = detect_except(&d, &[b[1].id]);
        assert_eq!(f2.count_styled("Dialogue"), 2);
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
