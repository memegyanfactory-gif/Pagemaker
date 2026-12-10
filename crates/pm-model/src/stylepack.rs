//! Style packs (MAN-01, MAN-20): a house style as data. Applying a pack sets
//! the trim, template, chapter openers, scene-break ornament, front-matter
//! numbering, body setting and the character styles used for inline kinds
//! (foreign words, titles, terms…) — all as one undoable command.

use serde::{Deserialize, Serialize};

use crate::doc::{Align, CharStyle, Document, Numbering, Role, Section, SectionKind, StyleSheet};
use crate::edit::{format_range, Command};
use crate::page::{find_preset, PageSetup};
use crate::templates;
use crate::units::Pt;

/// Character-style names created for inline kinds (MAN-03). The manuscript
/// pass labels text with these names; the pack decides how they look.
pub const INLINE_KINDS: [&str; 6] = ["Foreign", "Title", "Term", "Thought", "Emphasis", "Lead-in"];

/// Paragraph-style names created for block kinds (MAN-12). "Dialogue" is
/// set like the body (so a pack can change it in one place); "Ingredients"
/// and "Method" are the two halves of a recipe.
pub const BLOCK_KINDS: [&str; 9] = [
    "Epigraph",
    "Verse",
    "Letter",
    "Dedication",
    "Sidebar",
    "Dialogue",
    "Ingredients",
    "Method",
    "Chapter subtitle",
];

/// Named paragraph styles for the block kinds, derived from the body style.
pub fn block_styles(styles: &StyleSheet) -> Vec<crate::doc::NamedStyle> {
    let body = &styles.body;
    let b = body.font_size.0;
    let lead = body.leading.0;
    let mk = |name: &str, f: &dyn Fn(&mut crate::doc::ParagraphStyle)| {
        let mut st = body.clone();
        st.first_line_indent = Pt::ZERO;
        f(&mut st);
        crate::doc::NamedStyle {
            name: name.to_string(),
            based_on: None,
            next: None,
            style: st,
        }
    };
    vec![
        mk("Epigraph", &|s| {
            s.italic = true;
            s.font_size = Pt(b * 0.92);
            s.leading = Pt(lead * 0.95);
            s.left_indent = Pt(b * 6.0);
            s.right_indent = Pt(b * 2.0);
            s.align = Align::Left;
            s.space_after = Pt(lead * 0.5);
            s.hyphenate = false;
        }),
        mk("Verse", &|s| {
            s.left_indent = Pt(b * 2.5);
            s.align = Align::Left;
            s.hyphenate = false;
            s.space_before = Pt(lead * 0.25);
            s.space_after = Pt(lead * 0.25);
            s.keep_together = true;
        }),
        mk("Letter", &|s| {
            s.left_indent = Pt(b * 2.0);
            s.right_indent = Pt(b * 2.0);
            s.space_before = Pt(lead * 0.5);
            s.space_after = Pt(lead * 0.5);
        }),
        mk("Dedication", &|s| {
            s.italic = true;
            s.align = Align::Center;
            s.space_before = Pt(lead * 4.0);
            s.hyphenate = false;
        }),
        mk("Sidebar", &|s| {
            s.font_size = Pt(b * 0.9);
            s.leading = Pt(lead * 0.92);
            s.left_indent = Pt(b);
            s.right_indent = Pt(b);
            s.space_before = Pt(lead * 0.5);
            s.space_after = Pt(lead * 0.5);
            s.align = Align::Left;
        }),
        mk("Dialogue", &|s| {
            s.first_line_indent = body.first_line_indent;
        }),
        mk("Ingredients", &|s| {
            s.align = Align::Left;
            s.left_indent = Pt(b);
            s.space_before = Pt::ZERO;
            s.space_after = Pt::ZERO;
            s.hyphenate = false;
            s.keep_together = true;
        }),
        mk("Chapter subtitle", &|s| {
            s.italic = true;
            s.font_size = Pt(b * 1.1);
            s.leading = Pt(lead * 1.1);
            s.align = Align::Center;
            s.space_before = Pt::ZERO;
            s.space_after = Pt(lead * 1.5);
            s.hyphenate = false;
            s.keep_with_next = true;
        }),
        mk("Method", &|s| {
            s.align = Align::Left;
            s.space_before = Pt::ZERO;
            s.space_after = Pt(lead * 0.4);
        }),
    ]
}

/// Paragraph styles the lead-in, polish and AI passes treat as plain body
/// text (rules may have tagged them; they look like the body).
pub fn is_body_like(style: Option<&str>) -> bool {
    matches!(style, None | Some("Dialogue"))
}

/// Paragraph styles that sit between a chapter heading and its first
/// paragraph (subtitle, epigraph); that paragraph still opens the chapter
/// (drop cap, lead-in, no indent).
pub fn is_opening_matter(style: Option<&str>) -> bool {
    matches!(style, Some("Chapter subtitle" | "Epigraph"))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StylePack {
    pub name: String,
    pub description: String,
    /// Template the styles start from ("Book", "Report", "Newsletter", "Academic").
    pub template: String,
    /// Page-size preset name; `None` keeps the current size.
    pub trim: Option<String>,
    pub facing: bool,
    /// Heading level that starts a chapter.
    pub chapter_level: u8,
    pub chapter_recto: bool,
    /// Chapter sink as a fraction of the text height (0 = none).
    pub chapter_sink: f64,
    pub drop_cap_lines: u8,
    /// Words set in small caps after a chapter opening ("lead-in").
    pub lead_in_words: u8,
    pub chapter_align: Align,
    pub scene_break: String,
    /// Front matter numbered i, ii, iii; body restarts at 1.
    pub front_roman: bool,
    pub body_align: Align,
    /// Indent paragraphs (books) or space them (reports).
    pub indent_paragraphs: bool,
    /// Curly quotes, dashes and ellipses (applied by the app with pm-text).
    pub smart_quotes: bool,
    /// How each inline kind looks.
    pub inline: Vec<CharStyle>,
    /// Where the rules came from (for researched packs, MAN-21).
    pub sources: Vec<String>,
}

impl Default for StylePack {
    fn default() -> Self {
        StylePack {
            name: "Trade fiction".into(),
            description: String::new(),
            template: "Book".into(),
            trim: None,
            facing: true,
            chapter_level: 1,
            chapter_recto: false,
            chapter_sink: 0.25,
            drop_cap_lines: 0,
            lead_in_words: 0,
            chapter_align: Align::Center,
            scene_break: "*\u{2003}*\u{2003}*".into(),
            front_roman: true,
            body_align: Align::Justify,
            indent_paragraphs: true,
            smart_quotes: true,
            inline: default_inline(),
            sources: Vec::new(),
        }
    }
}

fn italic(name: &str) -> CharStyle {
    CharStyle {
        name: name.into(),
        italic: Some(true),
        ..CharStyle::default()
    }
}

/// Chicago-style inline treatment: italics for foreign words, titles, terms
/// being defined, thoughts and emphasis; small caps for chapter lead-ins.
pub fn default_inline() -> Vec<CharStyle> {
    let mut v: Vec<CharStyle> = ["Foreign", "Title", "Term", "Thought", "Emphasis"]
        .iter()
        .map(|n| italic(n))
        .collect();
    v.push(CharStyle {
        name: "Lead-in".into(),
        small_caps: Some(true),
        ..CharStyle::default()
    });
    v
}

/// The built-in packs (offline, always available).
pub fn builtin_packs() -> Vec<StylePack> {
    let base = StylePack::default();
    vec![
        StylePack {
            name: "Trade fiction".into(),
            description: "Novels: chapters open on a new page with a sink, a drop cap and small-caps lead-in; centred ornament for scene breaks; Chicago italics.".into(),
            trim: Some("5.5 × 8.5 in".into()),
            drop_cap_lines: 3,
            lead_in_words: 4,
            ..base.clone()
        },
        StylePack {
            name: "Literary fiction".into(),
            description: "Quieter openers: right-hand chapter starts, deep sink, small-caps lead-in, no drop cap.".into(),
            trim: Some("5 × 8 in".into()),
            chapter_recto: true,
            chapter_sink: 0.33,
            lead_in_words: 3,
            scene_break: "\u{2042}".into(),
            ..base.clone()
        },
        StylePack {
            name: "Memoir".into(),
            description: "Like trade fiction at 6 × 9 in, chapters on any page, gentle sink.".into(),
            trim: Some("6 × 9 in".into()),
            chapter_sink: 0.2,
            lead_in_words: 3,
            ..base.clone()
        },
        StylePack {
            name: "Non-fiction".into(),
            description: "Chapters on right-hand pages, left-aligned chapter titles, notes at the foot of the page.".into(),
            trim: Some("6 × 9 in".into()),
            chapter_recto: true,
            chapter_align: Align::Left,
            chapter_sink: 0.15,
            ..base.clone()
        },
        StylePack {
            name: "Academic".into(),
            description: "Chicago notes-bibliography look: A4/Letter, one column, generous margins, block paragraphs avoided.".into(),
            template: "Academic".into(),
            trim: None,
            facing: false,
            chapter_sink: 0.0,
            chapter_align: Align::Left,
            front_roman: true,
            ..base.clone()
        },
        StylePack {
            name: "Report".into(),
            description: "Business and technical reports: sans headings, ragged right, spaced paragraphs.".into(),
            template: "Report".into(),
            trim: None,
            facing: false,
            chapter_sink: 0.0,
            chapter_align: Align::Left,
            body_align: Align::Left,
            indent_paragraphs: false,
            front_roman: false,
            ..base.clone()
        },
        StylePack {
            name: "Poetry".into(),
            description: "Each poem on its own page, ragged right, line breaks kept, no hyphenation.".into(),
            trim: Some("6 × 9 in".into()),
            chapter_sink: 0.15,
            chapter_align: Align::Left,
            body_align: Align::Left,
            indent_paragraphs: false,
            ..base.clone()
        },
        StylePack {
            name: "Children's".into(),
            description: "Large type, short measure, chapters on new pages, no hyphenation.".into(),
            trim: Some("8 × 10 in".into()),
            drop_cap_lines: 2,
            body_align: Align::Left,
            ..base.clone()
        },
        StylePack {
            name: "Cookbook".into(),
            description: "Recipes start on a new page; ingredients and steps as lists; sans headings.".into(),
            template: "Report".into(),
            trim: Some("8 × 10 in".into()),
            facing: true,
            chapter_align: Align::Left,
            body_align: Align::Left,
            indent_paragraphs: false,
            ..base.clone()
        },
        StylePack {
            name: "Newsletter".into(),
            description: "Columns, bold sans headlines, compact type.".into(),
            template: "Newsletter".into(),
            trim: None,
            facing: false,
            chapter_sink: 0.0,
            chapter_align: Align::Left,
            front_roman: false,
            ..base
        },
    ]
}

/// File extension for saved style packs (MAN-22).
pub const PACK_EXTENSION: &str = "pmstyle";

#[derive(Serialize, Deserialize)]
struct PackFile {
    format: String,
    version: u32,
    pack: StylePack,
}

/// Serialise a pack to the `.pmstyle` JSON format.
pub fn pack_to_json(p: &StylePack) -> String {
    serde_json::to_string_pretty(&PackFile {
        format: "pagemaker-style".into(),
        version: 1,
        pack: p.clone(),
    })
    .unwrap_or_default()
}

/// Read a `.pmstyle` file (or a bare pack). Invalid values are clamped.
pub fn pack_from_json(s: &str) -> Result<StylePack, String> {
    let v: serde_json::Value =
        serde_json::from_str(s).map_err(|e| format!("not a style file: {e}"))?;
    let inner = if v.get("pack").is_some() {
        v["pack"].clone()
    } else {
        v
    };
    let mut p: StylePack =
        serde_json::from_value(inner).map_err(|e| format!("not a style file: {e}"))?;
    if p.name.trim().is_empty() {
        p.name = "Custom style".into();
    }
    p.chapter_level = p.chapter_level.clamp(1, 6);
    p.chapter_sink = p.chapter_sink.clamp(0.0, 0.6);
    p.drop_cap_lines = p.drop_cap_lines.min(5);
    p.lead_in_words = p.lead_in_words.min(12);
    if p.trim.as_deref().is_some_and(|t| find_preset(t).is_none()) {
        p.trim = None;
    }
    Ok(p)
}

/// One-line summary of what a pack will do, for the Typeset sheet.
pub fn summary(p: &StylePack) -> String {
    let mut v = vec![p.trim.clone().unwrap_or_else(|| "current size".into())];
    if p.chapter_recto {
        v.push("chapters on right-hand pages".into());
    }
    if p.drop_cap_lines >= 2 {
        v.push(format!("{}-line drop caps", p.drop_cap_lines));
    }
    if p.lead_in_words > 0 {
        v.push("small-caps lead-ins".into());
    }
    if p.front_roman {
        v.push("roman front matter".into());
    }
    v.join(" · ")
}

/// Build the command that applies `pack` to `doc` (one undo step).
pub fn apply(doc: &Document, pack: &StylePack) -> Command {
    let mut cmds = Vec::new();
    // Page setup: trim, facing, then the template's margins and type size.
    let mut base: PageSetup = doc.setup.clone();
    if let Some(p) = pack.trim.as_deref().and_then(find_preset) {
        let fresh = PageSetup::for_preset(&p);
        base.size = fresh.size;
        base.bleed = fresh.bleed;
    }
    base.facing_pages = pack.facing;
    let (mut setup, mut styles): (PageSetup, StyleSheet) = templates::apply(&pack.template, &base);
    setup.facing_pages = pack.facing;
    // Keep user-defined styles; the pack's block styles replace older ones.
    styles.custom = doc.styles.custom.clone();
    let mut kinds = block_styles(&styles);
    if !pack.indent_paragraphs {
        for k in &mut kinds {
            if k.style.space_after.0 <= 0.0 {
                k.style.space_after = Pt(k.style.leading.0 * 0.5);
            }
        }
    }
    for k in kinds {
        styles.custom.retain(|c| c.name != k.name);
        styles.custom.push(k);
    }
    for cs in &doc.styles.char_styles {
        if !pack.inline.iter().any(|p| p.name == cs.name) {
            styles.char_styles.push(cs.clone());
        }
    }
    for cs in &pack.inline {
        styles.char_styles.retain(|c| c.name != cs.name);
        styles.char_styles.push(cs.clone());
    }
    // Body setting.
    styles.body.align = pack.body_align;
    if !pack.indent_paragraphs {
        styles.body.first_line_indent = Pt::ZERO;
        if styles.body.space_after.0 <= 0.0 {
            styles.body.space_after = Pt(styles.body.leading.0 * 0.5);
        }
    }
    // Dialogue is set exactly like the final body (MAN-12).
    let body = styles.body.clone();
    if let Some(d) = styles.custom.iter_mut().find(|c| c.name == "Dialogue") {
        d.style = body;
    }
    // Chapter openers.
    let level = pack.chapter_level.clamp(1, 6) as usize;
    let text_h = (setup.size.height - setup.margins.top - setup.margins.bottom).0;
    let ch = &mut styles.headings[level - 1];
    ch.break_before = true;
    ch.start_recto = pack.chapter_recto && pack.facing;
    ch.sink = Pt(text_h * pack.chapter_sink.clamp(0.0, 0.6));
    ch.drop_cap_lines = pack.drop_cap_lines;
    ch.align = pack.chapter_align;
    cmds.push(Command::SetSetup(Box::new(setup)));
    cmds.push(Command::SetStyles(Box::new(styles)));
    cmds.push(Command::SetOrnament(pack.scene_break.clone()));

    // Lead-in small caps on the first words after each chapter heading.
    if let Some(story) = doc.stories.first() {
        let chapter = Role::Heading(level as u8);
        for (i, head) in story.blocks.iter().enumerate() {
            if head.role != chapter || pack.lead_in_words == 0 {
                continue;
            }
            let Some(first) = story.blocks[i + 1..]
                .iter()
                .find(|b| !b.hidden && !is_opening_matter(b.style.as_deref()))
            else {
                continue;
            };
            let w = [head, first];
            if w[1].role == Role::Paragraph && is_body_like(w[1].style.as_deref()) {
                let text = w[1].text();
                let skip = usize::from(pack.drop_cap_lines >= 2);
                let mut end = 0;
                for (n, (i, word)) in text.split_word_bound_indices().into_iter().enumerate() {
                    if n >= pack.lead_in_words as usize {
                        break;
                    }
                    end = i + word.len();
                }
                // With a drop cap, the first letter stays out of the lead-in.
                let start = if skip == 1 {
                    text.chars().next().map_or(0, char::len_utf8)
                } else {
                    0
                };
                if end > start {
                    let runs = format_range(&w[1].runs, start, end, |r| {
                        if r.char_style.is_none() {
                            r.char_style = Some("Lead-in".into());
                        }
                    });
                    cmds.push(Command::SetRuns {
                        block: w[1].id,
                        runs,
                    });
                }
            }
        }
        // Sections: front matter before the first chapter, body from it.
        if pack.front_roman && doc.sections.iter().any(|s| s.kind == SectionKind::Body) {
            // Structure already detected: keep it, number the front in roman.
            let mut sections = doc.sections.clone();
            for s in &mut sections {
                if s.kind == SectionKind::Front {
                    s.numbering = Numbering::Roman;
                }
            }
            cmds.push(Command::SetSections(sections));
        } else if pack.front_roman {
            let first_chapter = story.blocks.iter().position(|b| b.role == chapter);
            let mut sections = doc
                .sections
                .iter()
                .filter(|s| s.kind == SectionKind::Back)
                .cloned()
                .collect::<Vec<_>>();
            if let Some(fc) = first_chapter {
                if fc > 0 {
                    sections.insert(
                        0,
                        Section {
                            start: story.blocks[0].id,
                            kind: SectionKind::Front,
                            numbering: Numbering::Roman,
                            restart: true,
                        },
                    );
                }
                sections.insert(
                    usize::from(fc > 0),
                    Section {
                        start: story.blocks[fc].id,
                        kind: SectionKind::Body,
                        numbering: Numbering::Arabic,
                        restart: true,
                    },
                );
            }
            cmds.push(Command::SetSections(sections));
        }
    }
    Command::Batch(cmds)
}

/// Minimal word-boundary splitting (letters/digits vs everything else), so the
/// model crate needs no Unicode segmentation dependency.
trait WordBounds {
    fn split_word_bound_indices(&self) -> Vec<(usize, &str)>;
}

impl WordBounds for str {
    fn split_word_bound_indices(&self) -> Vec<(usize, &str)> {
        let mut out = Vec::new();
        let mut start = 0;
        let mut prev: Option<bool> = None;
        for (i, c) in self.char_indices() {
            let w = c.is_alphanumeric() || c == '\'' || c == '\u{2019}';
            if let Some(p) = prev {
                if p != w {
                    out.push((start, &self[start..i]));
                    start = i;
                }
            }
            prev = Some(w);
        }
        if start < self.len() {
            out.push((start, &self[start..]));
        }
        out.into_iter()
            .filter(|(_, s)| s.chars().next().is_some_and(|c| c.is_alphanumeric()))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{Run, StyleSheet};
    use crate::edit::History;
    use crate::page::{find_preset, PageSetup};

    #[test]
    fn every_pack_creates_the_block_kind_styles() {
        let mut d = Document::new(
            PageSetup::for_preset(&find_preset("A5").unwrap()),
            StyleSheet::book(Pt(10.0)),
        );
        let s = d.add_story();
        d.push_block(s, Role::Paragraph, vec![Run::plain("Text.")]);
        for pack in builtin_packs() {
            let mut x = d.clone();
            apply(&x, &pack).apply(&mut x).unwrap();
            for k in BLOCK_KINDS {
                assert!(x.styles.named(k).is_some(), "{}: {k}", pack.name);
            }
            let body = x.styles.body.clone();
            let dlg = x.styles.named("Dialogue").unwrap();
            assert_eq!(dlg, &body, "dialogue set like the body");
            let ing = x.styles.named("Ingredients").unwrap();
            assert!(ing.keep_together && !ing.hyphenate, "{}", pack.name);
        }
    }

    #[test]
    fn packs_apply_and_undo() {
        let mut d = Document::new(
            PageSetup::for_preset(&find_preset("A4").unwrap()),
            StyleSheet::book(Pt(10.0)),
        );
        let s = d.add_story();
        d.push_block(s, Role::Heading(2), vec![Run::plain("Preface")]);
        d.push_block(s, Role::Paragraph, vec![Run::plain("Short.")]);
        let ch = d.push_block(s, Role::Heading(1), vec![Run::plain("One")]);
        let p = d.push_block(
            s,
            Role::Paragraph,
            vec![Run::plain("It was a bright cold day in April.")],
        );
        let orig = d.clone();
        let packs = builtin_packs();
        assert_eq!(packs.len(), 10);
        for pack in &packs {
            assert!(!summary(pack).is_empty());
            if let Some(t) = &pack.trim {
                assert!(find_preset(t).is_some(), "pack {} trim {t}", pack.name);
            }
        }
        let fiction = &packs[0];
        let mut h = History::default();
        let cmd = apply(&d, fiction);
        h.apply(&mut d, "Typeset", cmd).unwrap();
        assert_eq!(d.styles.headings[0].drop_cap_lines, 3);
        assert!(d.styles.char_styles.iter().any(|c| c.name == "Lead-in"));
        let runs = &d.block(p).unwrap().runs;
        assert!(runs
            .iter()
            .any(|r| r.char_style.as_deref() == Some("Lead-in")));
        // Drop cap letter stays outside the lead-in.
        assert_eq!(runs[0].text, "I");
        assert_eq!(d.sections.len(), 2);
        assert_eq!(d.sections[1].start, ch);
        assert!((d.setup.size.width.0 - 5.5 * 72.0).abs() < 0.01);
        h.undo(&mut d);
        assert_eq!(d.styles, orig.styles);
        assert_eq!(d.stories, orig.stories);
        assert!(d.sections.is_empty());
    }
}

fn heading_key(t: &str) -> String {
    t.trim().trim_end_matches([':', '.']).to_lowercase()
}

/// Add a generated table of contents (MAN-32): reuse the manuscript's own
/// "Contents" heading (hiding the hand-typed list under it) or insert one
/// before the first chapter. One undo step; page numbers stay live.
pub fn contents_command(doc: &Document, depth: u8) -> Command {
    use crate::doc::{Block, BlockId, Toc};
    let mut cmds = Vec::new();
    let Some(story) = doc.stories.first() else {
        return Command::Batch(cmds);
    };
    if let Some(t) = &doc.toc {
        if doc.block(t.heading).is_some() {
            return Command::SetToc(Some(Toc {
                heading: t.heading,
                depth,
            }));
        }
    }
    let existing = story.blocks.iter().position(|b| {
        b.role.is_heading()
            && matches!(
                heading_key(&b.text()).as_str(),
                "contents" | "table of contents"
            )
    });
    let heading = match existing {
        Some(i) => {
            // Hide the typed list (until the next heading).
            for b in story.blocks[i + 1..]
                .iter()
                .take_while(|b| !b.role.is_heading())
            {
                if !b.hidden {
                    let mut x = b.clone();
                    x.hidden = true;
                    cmds.push(Command::ReplaceBlock { block: Box::new(x) });
                }
            }
            story.blocks[i].id
        }
        None => {
            let level = story
                .blocks
                .iter()
                .skip(1)
                .filter_map(|b| match b.role {
                    Role::Heading(l) => Some(l),
                    _ => None,
                })
                .min()
                .unwrap_or(1);
            // Before the body (first Body section), else before the first heading after the title.
            let body = doc
                .sections
                .iter()
                .find(|s| s.kind == SectionKind::Body)
                .and_then(|s| story.blocks.iter().position(|b| b.id == s.start));
            let index = body
                .or_else(|| {
                    story
                        .blocks
                        .iter()
                        .enumerate()
                        .skip(1)
                        .find(|(_, b)| b.role.is_heading())
                        .map(|(i, _)| i)
                })
                .unwrap_or(story.blocks.len().min(1));
            let mut scratch = doc.clone();
            let id = BlockId(scratch.fresh());
            cmds.push(Command::Insert {
                story: story.id,
                index,
                block: Box::new(Block::new(
                    id,
                    Role::Heading(level),
                    vec![crate::doc::Run::plain("Contents")],
                )),
            });
            id
        }
    };
    cmds.push(Command::SetToc(Some(Toc {
        heading,
        depth: depth.max(1),
    })));
    Command::Batch(cmds)
}

/// Add (or replace) a "Glossary" at the end of the book from accepted
/// glosses (MAN-31): one entry per term, sorted, term in bold.
pub fn glossary_command(doc: &Document, entries: &[(String, String)]) -> Command {
    use crate::doc::{Block, BlockId, Run};
    let mut cmds = Vec::new();
    let Some(story) = doc.stories.first() else {
        return Command::Batch(cmds);
    };
    let mut list: Vec<&(String, String)> = entries.iter().collect();
    list.sort_by_key(|(t, _)| t.to_lowercase());
    list.dedup_by_key(|(t, _)| t.to_lowercase());
    if list.is_empty() {
        return Command::Batch(cmds);
    }
    let level = story
        .blocks
        .iter()
        .skip(1)
        .filter_map(|b| match b.role {
            Role::Heading(l) => Some(l),
            _ => None,
        })
        .min()
        .unwrap_or(1);
    // Replace the entries of an earlier glossary, keeping its heading (a
    // section may start there).
    let mut blocks = Vec::new();
    let (heading, index) = match glossary_heading(doc) {
        Some(i) => {
            for b in glossary_entries(story, i) {
                cmds.push(Command::Delete { block: b.id });
            }
            (story.blocks[i].id, i + 1)
        }
        None => {
            let mut scratch = doc.clone();
            let id = BlockId(scratch.fresh());
            blocks.push(Block::new(
                id,
                Role::Heading(level),
                vec![Run::plain("Glossary")],
            ));
            (id, story.blocks.len())
        }
    };
    for (term, def) in list {
        let mut t = Run::plain(term.clone());
        t.emphasis.bold = true;
        let mut b = Block::new(
            BlockId(0),
            Role::Paragraph,
            vec![t, Run::plain(format!("\u{2002}{def}"))],
        );
        b.style = Some("Glossary".into());
        blocks.push(b);
    }
    for (k, b) in blocks.into_iter().enumerate() {
        cmds.push(Command::Insert {
            story: story.id,
            index: index + k,
            block: Box::new(b),
        });
    }
    // The glossary style: hanging indent, no first-line indent.
    if doc.styles.named("Glossary").is_none() {
        let mut styles = doc.styles.clone();
        let mut st = styles.body.clone();
        st.first_line_indent = Pt(-st.font_size.0 * 1.5);
        st.left_indent = Pt(st.font_size.0 * 1.5);
        st.align = Align::Left;
        st.space_after = Pt(st.leading.0 * 0.25);
        styles.custom.push(crate::doc::NamedStyle {
            name: "Glossary".into(),
            based_on: None,
            next: None,
            style: st,
        });
        cmds.push(Command::SetStyles(Box::new(styles)));
    }
    // The glossary is back matter: it opens a back section unless one
    // already started before it (MAN-14).
    if !doc.sections.is_empty() {
        let pos = |id: crate::doc::BlockId| story.blocks.iter().position(|b| b.id == id);
        let at = pos(heading).unwrap_or(story.blocks.len());
        let covered = doc
            .sections
            .iter()
            .any(|s| s.kind == SectionKind::Back && pos(s.start).is_some_and(|p| p <= at));
        if !covered {
            let mut sections = doc.sections.clone();
            sections.push(Section {
                start: heading,
                kind: SectionKind::Back,
                numbering: Numbering::Arabic,
                restart: false,
            });
            cmds.push(Command::SetSections(sections));
        }
    }
    Command::Batch(cmds)
}

/// Index of the glossary heading in the main story.
fn glossary_heading(doc: &Document) -> Option<usize> {
    doc.stories
        .first()?
        .blocks
        .iter()
        .position(|b| b.role.is_heading() && heading_key(&b.text()) == "glossary")
}

/// The entry blocks under the glossary heading at `i`.
fn glossary_entries(
    story: &crate::doc::Story,
    i: usize,
) -> impl Iterator<Item = &crate::doc::Block> {
    story.blocks[i + 1..]
        .iter()
        .take_while(|b| !b.role.is_heading())
}

/// Entries of the generated glossary as (term, definition).
pub fn glossary_list(doc: &Document) -> Vec<(String, String)> {
    let (Some(story), Some(i)) = (doc.stories.first(), glossary_heading(doc)) else {
        return Vec::new();
    };
    glossary_entries(story, i)
        .filter_map(|b| {
            let t = b.runs.first()?;
            let rest: String = b.runs[1..].iter().map(|r| r.text.as_str()).collect();
            Some((
                t.text.clone(),
                rest.trim_start_matches('\u{2002}').to_string(),
            ))
        })
        .collect()
}

/// Remove the generated glossary (heading, entries and the section it opened).
pub fn remove_glossary_command(doc: &Document) -> Command {
    let mut cmds = Vec::new();
    let (Some(story), Some(i)) = (doc.stories.first(), glossary_heading(doc)) else {
        return Command::Batch(cmds);
    };
    let heading = story.blocks[i].id;
    if doc.sections.iter().any(|s| s.start == heading) {
        let sections = doc
            .sections
            .iter()
            .filter(|s| s.start != heading)
            .cloned()
            .collect();
        cmds.push(Command::SetSections(sections));
    }
    for b in glossary_entries(story, i) {
        cmds.push(Command::Delete { block: b.id });
    }
    cmds.push(Command::Delete { block: heading });
    Command::Batch(cmds)
}

/// Name of the tightened body style the polish pass uses (pm-layout).
pub const TIGHT_STYLE: &str = "Body tight";
/// Name of the loosened body style the AI polish follow-up uses (pm-layout).
pub const LOOSE_STYLE: &str = "Body loose";

/// Undo what a pack and the polish pass derived, so a new pack can be applied
/// cleanly (MAN-34): lead-in small caps and the tight and loose body styles. Text and
/// every other style stay.
pub fn strip_derived(doc: &Document) -> Command {
    let mut cmds = Vec::new();
    for b in doc.stories.iter().flat_map(|s| s.blocks.iter()) {
        if b.runs
            .iter()
            .any(|r| r.char_style.as_deref() == Some("Lead-in"))
        {
            let mut runs = b.runs.clone();
            for r in &mut runs {
                if r.char_style.as_deref() == Some("Lead-in") {
                    r.char_style = None;
                }
            }
            cmds.push(Command::SetRuns { block: b.id, runs });
        }
        if matches!(b.style.as_deref(), Some(TIGHT_STYLE | LOOSE_STYLE)) {
            cmds.push(Command::SetBlockStyle {
                block: b.id,
                style: None,
            });
        }
    }
    Command::Batch(cmds)
}

#[cfg(test)]
mod backmatter_tests {
    use super::*;
    use crate::doc::{Run, StyleSheet};

    fn doc() -> Document {
        let mut d = Document::new(
            PageSetup::for_preset(&find_preset("A5").unwrap()),
            StyleSheet::book(Pt(10.0)),
        );
        let s = d.add_story();
        d.push_block(s, Role::Heading(1), vec![Run::plain("The Book")]);
        d.push_block(s, Role::Heading(2), vec![Run::plain("Contents")]);
        d.push_block(
            s,
            Role::Paragraph,
            vec![Run::plain("Chapter One ....... 1")],
        );
        d.push_block(s, Role::Heading(2), vec![Run::plain("Chapter One")]);
        d.push_block(s, Role::Paragraph, vec![Run::plain("Text.")]);
        d
    }

    #[test]
    fn contents_reuses_the_typed_heading_and_hides_its_list() {
        let mut d = doc();
        let inv = contents_command(&d, 1).apply(&mut d).unwrap();
        let b = &d.stories[0].blocks;
        assert_eq!(d.toc.as_ref().unwrap().heading, b[1].id);
        assert!(b[2].hidden);
        inv.apply(&mut d).unwrap();
        assert!(d.toc.is_none());
        assert!(!d.stories[0].blocks[2].hidden);
    }

    #[test]
    fn contents_is_inserted_before_the_first_chapter() {
        let mut d = doc();
        let s = d.stories[0].id;
        d.stories[0].blocks.remove(1);
        d.stories[0].blocks.remove(1);
        let _ = s;
        contents_command(&d, 1).apply(&mut d).unwrap();
        let b = &d.stories[0].blocks;
        assert_eq!(b[1].text(), "Contents");
        assert_eq!(d.toc.as_ref().unwrap().heading, b[1].id);
        // The id counter moved past the explicit id.
        let id = b[1].id.0;
        assert!(d.fresh() > id);
    }

    #[test]
    fn glossary_is_sorted_and_replaced_not_duplicated() {
        let mut d = doc();
        let e = vec![
            ("kist".to_string(), "A chest.".to_string()),
            ("bothy".to_string(), "A hut.".to_string()),
        ];
        glossary_command(&d, &e).apply(&mut d).unwrap();
        let n = d.stories[0].blocks.len();
        let texts: Vec<String> = d.stories[0].blocks.iter().map(|b| b.text()).collect();
        assert_eq!(texts[n - 3], "Glossary");
        assert!(texts[n - 2].starts_with("bothy"));
        assert!(texts[n - 1].starts_with("kist"));
        assert!(d.styles.named("Glossary").is_some());
        glossary_command(&d, &e[..1]).apply(&mut d).unwrap();
        let texts: Vec<String> = d.stories[0].blocks.iter().map(|b| b.text()).collect();
        assert_eq!(texts.iter().filter(|t| *t == "Glossary").count(), 1);
        assert!(texts.last().unwrap().starts_with("kist"));
        assert_eq!(
            glossary_list(&d),
            vec![("kist".to_string(), "A chest.".to_string())]
        );
    }

    #[test]
    fn glossary_opens_a_back_section_and_can_be_removed() {
        let mut d = doc();
        let first = d.stories[0].blocks[0].id;
        let ch = d.stories[0].blocks[3].id;
        d.sections = vec![
            Section {
                start: first,
                kind: SectionKind::Front,
                numbering: Numbering::Roman,
                restart: true,
            },
            Section {
                start: ch,
                kind: SectionKind::Body,
                numbering: Numbering::Arabic,
                restart: true,
            },
        ];
        let before = d.clone();
        let e = vec![("kist".to_string(), "A chest.".to_string())];
        glossary_command(&d, &e).apply(&mut d).unwrap();
        let heading = d.stories[0]
            .blocks
            .iter()
            .find(|b| b.text() == "Glossary")
            .unwrap()
            .id;
        assert_eq!(d.sections.len(), 3);
        assert_eq!(d.sections[2].start, heading);
        assert_eq!(d.sections[2].kind, SectionKind::Back);
        // Regenerating keeps the heading, so the section stays valid.
        glossary_command(&d, &e).apply(&mut d).unwrap();
        assert_eq!(d.sections.len(), 3);
        assert!(d.block(heading).is_some());
        remove_glossary_command(&d).apply(&mut d).unwrap();
        assert_eq!(d.sections, before.sections);
        assert_eq!(d.stories[0].blocks.len(), before.stories[0].blocks.len());
    }

    #[test]
    fn strip_derived_removes_lead_ins_and_tight_style() {
        let mut d = doc();
        let p = d.stories[0].blocks[4].id;
        let mut lead = Run::plain("Te");
        lead.char_style = Some("Lead-in".into());
        let mut b = d.block(p).unwrap().clone();
        b.runs = vec![lead, Run::plain("xt.")];
        b.style = Some(TIGHT_STYLE.into());
        Command::ReplaceBlock { block: Box::new(b) }
            .apply(&mut d)
            .unwrap();
        strip_derived(&d).apply(&mut d).unwrap();
        let b = d.block(p).unwrap();
        assert!(b.runs.iter().all(|r| r.char_style.is_none()));
        assert_eq!(b.style, None);
        assert_eq!(b.text(), "Text.");
    }
}

#[cfg(test)]
mod pack_file_tests {
    use super::*;

    #[test]
    fn pmstyle_round_trips_and_clamps() {
        for p in builtin_packs() {
            let back = pack_from_json(&pack_to_json(&p)).unwrap();
            assert_eq!(back, p);
        }
        let bad = r#"{"name":"","chapter_sink":9,"drop_cap_lines":40,"trim":"Moon"}"#;
        let p = pack_from_json(bad).unwrap();
        assert_eq!(p.name, "Custom style");
        assert!(p.chapter_sink <= 0.6 && p.drop_cap_lines <= 5 && p.trim.is_none());
        assert!(pack_from_json("not json").is_err());
    }
}
