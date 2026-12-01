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

/// Paragraph-style names created for block kinds (MAN-12).
pub const BLOCK_KINDS: [&str; 5] = ["Epigraph", "Verse", "Letter", "Dedication", "Sidebar"];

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
    ]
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
        for w in story.blocks.windows(2) {
            if w[0].role == chapter && w[1].role == Role::Paragraph && pack.lead_in_words > 0 {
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
