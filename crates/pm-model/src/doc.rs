//! Semantic layer of the document model (architecture §3, schema v1 = IMP-01).
//!
//! A document holds *stories*; a story is an ordered list of *blocks* with stable
//! IDs. Layout never mutates this tree: frames, lines and pages are derived from it.
//! Notes and assets live beside the stories and are referenced by ID.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::page::PageSetup;
use crate::units::Pt;

/// Stable identifier for a block. Never reused within a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct BlockId(pub u64);

/// Stable identifier for a story.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct StoryId(pub u64);

/// Stable identifier for a footnote or endnote.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct NoteId(pub u64);

/// Stable identifier for an embedded asset (image).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AssetId(pub u64);

/// Semantic role of a block. Styles are chosen from the role (STY-03).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Role {
    /// Heading level 1–6.
    Heading(u8),
    Paragraph,
    /// List item; `level` starts at 1.
    ListItem {
        level: u8,
        ordered: bool,
    },
    BlockQuote,
    Caption,
    /// Preformatted code; line breaks in the text are kept.
    Code,
    /// A table; content is in [`Block::table`].
    Table,
    /// An image; content is in [`Block::figure`], its caption in `runs`.
    Figure,
    /// Forced page break.
    PageBreak,
    /// A scene break inside a chapter; drawn as the style pack's ornament (MAN-04).
    SceneBreak,
}

impl Role {
    pub fn is_heading(self) -> bool {
        matches!(self, Role::Heading(_))
    }

    /// Short human name for the UI, the import review and the AI layer.
    pub fn label(self) -> String {
        match self {
            Role::Heading(l) => format!("Heading {l}"),
            Role::Paragraph => "Paragraph".into(),
            Role::ListItem { level, ordered } => format!(
                "{} list, level {level}",
                if ordered { "Numbered" } else { "Bulleted" }
            ),
            Role::BlockQuote => "Quote".into(),
            Role::Caption => "Caption".into(),
            Role::Code => "Code".into(),
            Role::Table => "Table".into(),
            Role::Figure => "Figure".into(),
            Role::PageBreak => "Page break".into(),
            Role::SceneBreak => "Scene break".into(),
        }
    }
}

/// Inline formatting on a run of text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Emphasis {
    pub italic: bool,
    pub bold: bool,
    pub underline: bool,
    pub strike: bool,
    pub superscript: bool,
    pub subscript: bool,
    pub small_caps: bool,
    pub code: bool,
}

/// A run of text with uniform formatting. A run with `note` set (and usually
/// empty text) is a footnote reference; layout draws the note's number.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Run {
    pub text: String,
    #[serde(default)]
    pub emphasis: Emphasis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<NoteId>,
    /// Named character style (STY-01).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub char_style: Option<String>,
}

impl Run {
    pub fn plain(text: impl Into<String>) -> Run {
        Run {
            text: text.into(),
            ..Run::default()
        }
    }

    pub fn styled(text: impl Into<String>, emphasis: Emphasis) -> Run {
        Run {
            text: text.into(),
            emphasis,
            ..Run::default()
        }
    }

    pub fn note_ref(note: NoteId) -> Run {
        Run {
            note: Some(note),
            ..Run::default()
        }
    }
}

/// Where a block came from (provenance layer, architecture §3.1).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Provenance {
    /// 1-based page in the source file, when the source is paginated.
    pub page: Option<u32>,
    /// Box in source page points: x, y (top-left origin), width, height.
    pub bbox: Option<[f32; 4]>,
    /// 0..1 confidence in the role.
    pub confidence: Option<f32>,
    /// What assigned the role: "docx-style", "markdown", "rules", "ai:<model>", "user".
    pub labelled_by: Option<String>,
    /// Original style name in the source (DOCX style, PDF font), kept as a hint.
    pub source_style: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableCell {
    pub blocks: Vec<Block>,
    #[serde(default = "one")]
    pub colspan: u16,
    #[serde(default = "one")]
    pub rowspan: u16,
}

fn one() -> u16 {
    1
}

impl TableCell {
    /// A one-paragraph cell. Its block ID is 0; [`Document::assign_ids`] fixes it.
    pub fn text(t: impl Into<String>) -> TableCell {
        TableCell::runs(vec![Run::plain(t)])
    }

    pub fn runs(runs: Vec<Run>) -> TableCell {
        TableCell {
            blocks: vec![Block::new(BlockId(0), Role::Paragraph, runs)],
            colspan: 1,
            rowspan: 1,
        }
    }

    pub fn plain_text(&self) -> String {
        self.blocks
            .iter()
            .map(|b| b.text())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TableRow {
    pub cells: Vec<TableCell>,
    /// Header rows repeat when a table breaks across frames (LAY-09).
    #[serde(default)]
    pub header: bool,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Table {
    pub rows: Vec<TableRow>,
    /// Relative column widths; empty = automatic.
    #[serde(default)]
    pub col_widths: Vec<f32>,
}

impl Table {
    pub fn columns(&self) -> usize {
        self.rows
            .iter()
            .map(|r| r.cells.iter().map(|c| c.colspan.max(1) as usize).sum())
            .max()
            .unwrap_or(0)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Figure {
    pub asset: AssetId,
    #[serde(default)]
    pub alt: String,
    /// Width as a fraction of the column measure (0..=1]; 1 = full width.
    #[serde(default = "full")]
    pub width: f32,
}

fn full() -> f32 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Block {
    pub id: BlockId,
    pub role: Role,
    #[serde(default)]
    pub runs: Vec<Run>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub table: Option<Box<Table>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub figure: Option<Figure>,
    /// Named paragraph style overriding the role's default (STY-01).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// First number of an ordered list that restarts here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list_start: Option<u32>,
    /// Kept in the document but not printed (editorial notes, MAN-15).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prov: Option<Provenance>,
}

impl Block {
    pub fn new(id: BlockId, role: Role, runs: Vec<Run>) -> Block {
        Block {
            id,
            role,
            runs,
            table: None,
            figure: None,
            style: None,
            list_start: None,
            hidden: false,
            prov: None,
        }
    }

    /// Plain text of the block (table cells joined by tabs and newlines).
    pub fn text(&self) -> String {
        if let Some(t) = &self.table {
            return t
                .rows
                .iter()
                .map(|r| {
                    r.cells
                        .iter()
                        .map(|c| c.plain_text())
                        .collect::<Vec<_>>()
                        .join("\t")
                })
                .collect::<Vec<_>>()
                .join("\n");
        }
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Story {
    pub id: StoryId,
    pub blocks: Vec<Block>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoteKind {
    Footnote,
    Endnote,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub id: NoteId,
    pub kind: NoteKind,
    pub blocks: Vec<Block>,
}

/// An embedded image. Bytes are shared so cloning a document (undo) is cheap;
/// they are stored in the native file's assets folder, not in the JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Asset {
    pub id: AssetId,
    /// File name inside the native file's assets folder.
    pub name: String,
    pub mime: String,
    #[serde(skip)]
    pub bytes: Arc<Vec<u8>>,
    pub width_px: u32,
    pub height_px: u32,
}

/// Running headers/footers found in the source (IMP-09, IMP-17), kept out of the body.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Furniture {
    pub headers: Vec<String>,
    pub footers: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    pub title: String,
    pub author: String,
    /// BCP 47 language tag, e.g. "en-US".
    pub language: String,
    /// Source file name of the last import.
    pub source: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Align {
    Left,
    Justify,
    Center,
    Right,
}

/// Typeface family. Concrete fonts are resolved by `pm-text`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Family {
    #[default]
    Serif,
    Sans,
    Mono,
}

/// Paragraph style properties.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ParagraphStyle {
    pub family: Family,
    pub font_size: Pt,
    pub leading: Pt,
    pub space_before: Pt,
    pub space_after: Pt,
    pub first_line_indent: Pt,
    pub left_indent: Pt,
    pub right_indent: Pt,
    pub align: Align,
    pub hyphenate: bool,
    pub keep_with_next: bool,
    /// Never split this paragraph across frames.
    pub keep_together: bool,
    /// Start on a right-hand (recto) page; a blank page is added if needed (MAN-04).
    pub start_recto: bool,
    /// Extra space above the paragraph at the top of a page (chapter sink),
    /// kept even where space-before is normally dropped.
    pub sink: Pt,
    /// Drop cap: number of lines the initial letter spans (0 = none).
    pub drop_cap_lines: u8,
    /// Always start in a new frame/page.
    pub break_before: bool,
    pub bold: bool,
    pub italic: bool,
    /// sRGB text colour.
    pub color: [u8; 3],
    /// Letter spacing in thousandths of an em.
    pub tracking: f32,
    /// Minimum lines kept together at the bottom (orphans) / top (widows) of a frame.
    pub orphans: u8,
    pub widows: u8,
    /// An installed or bundled family by name ("Garamond"), used instead of
    /// `family` when available; `family` is the fallback (TYPO-01).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub family_name: Option<String>,
    /// BCP 47 language for hyphenation; `None` = the document language (TYPO-04).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Tab stops; empty = a stop every half inch (TYPO-06).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tabs: Vec<TabStop>,
    /// Old-style figures (OpenType `onum`) where the font has them.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub oldstyle_figures: bool,
    /// Set paragraphs with this many lines more or fewer than the optimum
    /// (TeX's looseness; the polish pass uses -1 to pull back runt lines).
    #[serde(default, skip_serializing_if = "is_zero_i8")]
    pub looseness: i8,
}

fn is_zero_i8(v: &i8) -> bool {
    *v == 0
}

/// How text lines up at a tab stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TabAlign {
    #[default]
    Left,
    Center,
    Right,
    /// The decimal separator sits on the stop.
    Decimal,
}

/// What fills the space before the text at a tab stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TabLeader {
    #[default]
    None,
    Dots,
    Dashes,
    Underline,
}

/// A tab stop (TYPO-06), measured from the left edge of the text column.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TabStop {
    pub position: Pt,
    pub align: TabAlign,
    pub leader: TabLeader,
    /// Character aligned by a decimal tab; `None` = the language's separator.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decimal: Option<char>,
}

impl Default for ParagraphStyle {
    fn default() -> Self {
        ParagraphStyle {
            family: Family::Serif,
            font_size: Pt(10.0),
            leading: Pt(13.5),
            space_before: Pt::ZERO,
            space_after: Pt::ZERO,
            first_line_indent: Pt::ZERO,
            left_indent: Pt::ZERO,
            right_indent: Pt::ZERO,
            align: Align::Left,
            hyphenate: true,
            keep_with_next: false,
            keep_together: false,
            start_recto: false,
            sink: Pt::ZERO,
            drop_cap_lines: 0,
            break_before: false,
            bold: false,
            italic: false,
            color: [0x1a, 0x1a, 0x1a],
            tracking: 0.0,
            orphans: 2,
            widows: 2,
            family_name: None,
            language: None,
            tabs: Vec::new(),
            oldstyle_figures: false,
            looseness: 0,
        }
    }
}

/// A user-defined paragraph style (STY-01).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamedStyle {
    pub name: String,
    #[serde(default)]
    pub based_on: Option<String>,
    /// Style given to the paragraph typed after this one.
    #[serde(default)]
    pub next: Option<String>,
    pub style: ParagraphStyle,
}

/// A character style (STY-01): only the fields that are `Some` override the paragraph.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CharStyle {
    pub name: String,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub small_caps: Option<bool>,
    pub color: Option<[u8; 3]>,
    pub family: Option<Family>,
    /// Size relative to the paragraph, e.g. 0.9.
    pub scale: Option<f32>,
    /// Installed or bundled family by name, over `family` (TYPO-01).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub family_name: Option<String>,
    /// Letter spacing in thousandths of an em; replaces the paragraph's (TYPO-02).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracking: Option<f32>,
    /// Baseline shift in points, positive = up (TYPO-02).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baseline_shift: Option<f32>,
    /// Old-style figures (OpenType `onum`; TYPO-07).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oldstyle_figures: Option<bool>,
}

/// Role → style mapping for a document (STY-03) plus named styles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StyleSheet {
    /// Name of the template this sheet came from ("Book", "Report", …).
    #[serde(default)]
    pub template: String,
    pub body: ParagraphStyle,
    pub headings: [ParagraphStyle; 6],
    pub list_item: ParagraphStyle,
    pub quote: ParagraphStyle,
    pub caption: ParagraphStyle,
    pub code: ParagraphStyle,
    pub footnote: ParagraphStyle,
    pub table_cell: ParagraphStyle,
    #[serde(default)]
    pub custom: Vec<NamedStyle>,
    #[serde(default)]
    pub char_styles: Vec<CharStyle>,
}

impl StyleSheet {
    /// A book-like default scaled to a base body size.
    pub fn book(base: Pt) -> StyleSheet {
        let b = base.0;
        let body = ParagraphStyle {
            font_size: base,
            leading: Pt((b * 1.35 * 4.0).round() / 4.0),
            first_line_indent: Pt(b * 1.5),
            align: Align::Justify,
            ..ParagraphStyle::default()
        };
        let heading = |scale: f64, before: f64, after: f64| ParagraphStyle {
            font_size: Pt(b * scale),
            leading: Pt(b * scale * 1.2),
            space_before: Pt(b * before),
            space_after: Pt(b * after),
            first_line_indent: Pt::ZERO,
            align: Align::Left,
            hyphenate: false,
            keep_with_next: true,
            bold: true,
            ..body.clone()
        };
        let plain = ParagraphStyle {
            first_line_indent: Pt::ZERO,
            align: Align::Left,
            ..body.clone()
        };
        StyleSheet {
            template: "Book".into(),
            headings: [
                heading(2.0, 2.0, 1.0),
                heading(1.4, 1.6, 0.6),
                heading(1.15, 1.2, 0.4),
                heading(1.0, 1.0, 0.3),
                ParagraphStyle {
                    italic: true,
                    ..heading(1.0, 1.0, 0.3)
                },
                ParagraphStyle {
                    bold: false,
                    ..heading(0.95, 0.8, 0.2)
                },
            ],
            list_item: ParagraphStyle {
                left_indent: Pt(b * 1.5),
                ..plain.clone()
            },
            quote: ParagraphStyle {
                left_indent: Pt(b * 2.0),
                right_indent: Pt(b * 1.0),
                space_before: Pt(b * 0.5),
                space_after: Pt(b * 0.5),
                italic: true,
                ..plain.clone()
            },
            caption: ParagraphStyle {
                font_size: Pt(b * 0.85),
                leading: Pt(b * 0.85 * 1.3),
                space_before: Pt(b * 0.4),
                space_after: Pt(b * 0.8),
                italic: true,
                ..plain.clone()
            },
            code: ParagraphStyle {
                family: Family::Mono,
                font_size: Pt(b * 0.85),
                leading: Pt(b * 0.85 * 1.35),
                space_before: Pt(b * 0.5),
                space_after: Pt(b * 0.5),
                left_indent: Pt(b * 1.0),
                hyphenate: false,
                keep_together: true,
                ..plain.clone()
            },
            footnote: ParagraphStyle {
                font_size: Pt(b * 0.8),
                leading: Pt(b * 0.8 * 1.3),
                ..plain.clone()
            },
            table_cell: ParagraphStyle {
                font_size: Pt(b * 0.9),
                leading: Pt(b * 0.9 * 1.3),
                hyphenate: false,
                ..plain
            },
            body,
            custom: Vec::new(),
            char_styles: Vec::new(),
        }
    }

    pub fn for_role(&self, role: Role) -> &ParagraphStyle {
        match role {
            Role::Heading(l) => &self.headings[(l.clamp(1, 6) - 1) as usize],
            Role::Paragraph | Role::PageBreak | Role::SceneBreak => &self.body,
            Role::ListItem { .. } => &self.list_item,
            Role::BlockQuote => &self.quote,
            Role::Caption | Role::Figure => &self.caption,
            Role::Code => &self.code,
            Role::Table => &self.table_cell,
        }
    }

    /// The style for a block: its named style when set and defined, else its role's.
    pub fn for_block(&self, block: &Block) -> &ParagraphStyle {
        block
            .style
            .as_deref()
            .and_then(|n| self.named(n))
            .unwrap_or_else(|| self.for_role(block.role))
    }

    pub fn named(&self, name: &str) -> Option<&ParagraphStyle> {
        self.custom
            .iter()
            .find(|s| s.name == name)
            .map(|s| &s.style)
    }

    pub fn char_style(&self, name: &str) -> Option<&CharStyle> {
        self.char_styles.iter().find(|s| s.name == name)
    }

    /// Every font family named by a paragraph or character style, sorted and
    /// unique — the fonts to load before layout (TYPO-01, TYPO-26).
    pub fn family_names(&self) -> Vec<String> {
        let mut v: Vec<String> = [
            &self.body,
            &self.list_item,
            &self.quote,
            &self.caption,
            &self.code,
            &self.footnote,
            &self.table_cell,
        ]
        .into_iter()
        .chain(self.headings.iter())
        .chain(self.custom.iter().map(|s| &s.style))
        .filter_map(|s| s.family_name.clone())
        .chain(
            self.char_styles
                .iter()
                .filter_map(|c| c.family_name.clone()),
        )
        .collect();
        v.sort_by_key(|n| n.to_lowercase());
        v.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        v
    }
}

fn default_ornament() -> String {
    "*\u{2003}*\u{2003}*".into()
}

/// What part of a book a section is (MAN-02).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SectionKind {
    Front,
    #[default]
    Body,
    Back,
}

/// Page-number style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Numbering {
    #[default]
    Arabic,
    /// i, ii, iii…
    Roman,
    /// No folio printed.
    None,
}

/// A section starts at a block and runs to the next section (MAN-02, PAGE-23).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub start: BlockId,
    pub kind: SectionKind,
    #[serde(default)]
    pub numbering: Numbering,
    /// Restart page numbers at 1 where the section starts.
    #[serde(default)]
    pub restart: bool,
}

/// Schema version written into the native file (FILE-04).
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Document {
    #[serde(default)]
    pub meta: Meta,
    pub setup: PageSetup,
    pub styles: StyleSheet,
    pub stories: Vec<Story>,
    #[serde(default)]
    pub notes: Vec<Note>,
    #[serde(default)]
    pub assets: Vec<Asset>,
    #[serde(default)]
    pub furniture: Furniture,
    /// Manually placed frames, images and shapes (presentation layer).
    #[serde(default)]
    pub items: Vec<crate::items::PageItem>,
    /// Front matter / body / back matter with their own page numbering (MAN-02).
    #[serde(default)]
    pub sections: Vec<Section>,
    /// Ornament printed for scene breaks.
    #[serde(default = "default_ornament")]
    pub scene_break: String,
    /// Generated table of contents (MAN-32, EXP-30).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toc: Option<Toc>,
    /// Manuscript autopilot: the house style applied and every suggestion
    /// with the user's decision (MAN-34, MAN-51).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manuscript: Option<Box<crate::manuscript::ManuscriptState>>,
    next_id: u64,
}

/// A table of contents generated under a heading block: one entry per
/// heading down to `depth`, with live page numbers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Toc {
    /// The "Contents" heading the entries follow.
    pub heading: BlockId,
    /// Deepest heading level listed (1 = chapters only).
    pub depth: u8,
}

impl Document {
    pub fn new(setup: PageSetup, styles: StyleSheet) -> Document {
        Document {
            meta: Meta::default(),
            setup,
            styles,
            stories: Vec::new(),
            notes: Vec::new(),
            assets: Vec::new(),
            furniture: Furniture::default(),
            items: Vec::new(),
            sections: Vec::new(),
            scene_break: default_ornament(),
            toc: None,
            manuscript: None,
            next_id: 1,
        }
    }

    /// A fresh ID, unique across blocks, stories, notes and assets.
    /// Keep `next_id` above an ID given explicitly.
    pub fn reserve(&mut self, id: u64) {
        if self.next_id <= id {
            self.next_id = id + 1;
        }
    }

    pub fn fresh(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn add_story(&mut self) -> StoryId {
        let id = StoryId(self.fresh());
        self.stories.push(Story {
            id,
            blocks: Vec::new(),
        });
        id
    }

    pub fn push_block(&mut self, story: StoryId, role: Role, runs: Vec<Run>) -> BlockId {
        let id = BlockId(self.fresh());
        self.push(story, Block::new(id, role, runs))
    }

    /// Append a fully built block; a zero ID is replaced by a fresh one.
    pub fn push(&mut self, story: StoryId, mut block: Block) -> BlockId {
        if block.id.0 == 0 {
            block.id = BlockId(self.fresh());
        }
        let id = block.id;
        self.stories
            .iter_mut()
            .find(|s| s.id == story)
            .expect("story exists")
            .blocks
            .push(block);
        id
    }

    pub fn add_note(&mut self, kind: NoteKind, blocks: Vec<Block>) -> NoteId {
        let id = NoteId(self.fresh());
        self.notes.push(Note { id, kind, blocks });
        id
    }

    pub fn add_asset(
        &mut self,
        name: impl Into<String>,
        mime: impl Into<String>,
        bytes: Vec<u8>,
        width_px: u32,
        height_px: u32,
    ) -> AssetId {
        let id = AssetId(self.fresh());
        self.assets.push(Asset {
            id,
            name: name.into(),
            mime: mime.into(),
            bytes: Arc::new(bytes),
            width_px,
            height_px,
        });
        id
    }

    pub fn note(&self, id: NoteId) -> Option<&Note> {
        self.notes.iter().find(|n| n.id == id)
    }

    pub fn asset(&self, id: AssetId) -> Option<&Asset> {
        self.assets.iter().find(|a| a.id == id)
    }

    pub fn item(&self, id: crate::items::ItemId) -> Option<&crate::items::PageItem> {
        self.items.iter().find(|i| i.id == id)
    }

    /// Text frames of a story in thread order.
    pub fn frames_of(&self, story: StoryId) -> Vec<&crate::items::PageItem> {
        let mut v: Vec<_> = self
            .items
            .iter()
            .filter(
                |i| matches!(i.kind, crate::items::ItemKind::Text { story: s, .. } if s == story),
            )
            .collect();
        v.sort_by_key(|i| match i.kind {
            crate::items::ItemKind::Text { order, .. } => (order, i.id.0),
            _ => (0, i.id.0),
        });
        v
    }

    pub fn block(&self, id: BlockId) -> Option<&Block> {
        self.stories
            .iter()
            .flat_map(|s| s.blocks.iter())
            .find(|b| b.id == id)
    }

    pub fn block_mut(&mut self, id: BlockId) -> Option<&mut Block> {
        self.stories
            .iter_mut()
            .flat_map(|s| s.blocks.iter_mut())
            .find(|b| b.id == id)
    }

    /// Give every block with ID 0 (table cells, note bodies built by importers) a
    /// fresh ID, and make sure `next_id` is above every ID in use.
    pub fn assign_ids(&mut self) {
        let mut max = self.next_id.saturating_sub(1);
        let mut seen = |id: u64| max = max.max(id);
        for s in &self.stories {
            seen(s.id.0);
            for b in &s.blocks {
                visit_ids(b, &mut seen);
            }
        }
        for n in &self.notes {
            seen(n.id.0);
            for b in &n.blocks {
                visit_ids(b, &mut seen);
            }
        }
        for a in &self.assets {
            seen(a.id.0);
        }
        for i in &self.items {
            seen(i.id.0);
        }
        self.next_id = max + 1;
        let mut next = self.next_id;
        let mut fix = |b: &mut Block| {
            if b.id.0 == 0 {
                b.id = BlockId(next);
                next += 1;
            }
        };
        for s in &mut self.stories {
            for b in &mut s.blocks {
                fix_ids(b, &mut fix);
            }
        }
        for n in &mut self.notes {
            for b in &mut n.blocks {
                fix_ids(b, &mut fix);
            }
        }
        self.next_id = next;
    }

    /// Words in the body text (stories, tables, notes).
    pub fn word_count(&self) -> usize {
        let words = |b: &Block| b.text().split_whitespace().count();
        self.stories
            .iter()
            .flat_map(|s| s.blocks.iter())
            .chain(self.notes.iter().flat_map(|n| n.blocks.iter()))
            .map(words)
            .sum()
    }

    #[cfg(test)]
    pub(crate) fn sync_next_id(&mut self, other: &Document) {
        self.next_id = other.next_id;
    }

    /// Number of the note in reading order (1-based), per kind.
    pub fn note_number(&self, id: NoteId) -> Option<usize> {
        let kind = self.note(id)?.kind;
        let mut n = 0;
        for b in self.stories.iter().flat_map(|s| s.blocks.iter()) {
            for r in &b.runs {
                if let Some(nid) = r.note {
                    if self.note(nid).is_some_and(|x| x.kind == kind) {
                        n += 1;
                        if nid == id {
                            return Some(n);
                        }
                    }
                }
            }
        }
        None
    }

    /// Build a single-story document from lightweight Markdown-ish text:
    /// `# ` / `## ` / `### ` headings, `- ` bullets, `1. ` numbered items, `> ` quotes,
    /// blank-line-separated paragraphs. (Stand-in until the real importers, IMP-11.)
    pub fn from_simple_markdown(setup: PageSetup, styles: StyleSheet, src: &str) -> Document {
        let mut d = Document::new(setup, styles);
        let story = d.add_story();
        let mut para = String::new();
        let flush = |d: &mut Document, para: &mut String| {
            if !para.trim().is_empty() {
                d.push_block(
                    story,
                    Role::Paragraph,
                    vec![Run::plain(para.trim().to_string())],
                );
            }
            para.clear();
        };
        for line in src.lines() {
            let t = line.trim();
            if t.is_empty() {
                flush(&mut d, &mut para);
                continue;
            }
            let hashes = t.chars().take_while(|&c| c == '#').count();
            let numbered = t
                .split_once(". ")
                .filter(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
            let (role, text) = if (1..=3).contains(&hashes) && t[hashes..].starts_with(' ') {
                (Some(Role::Heading(hashes as u8)), t[hashes + 1..].trim())
            } else if let Some(rest) = t.strip_prefix("- ") {
                (
                    Some(Role::ListItem {
                        level: 1,
                        ordered: false,
                    }),
                    rest,
                )
            } else if let Some((_, rest)) = numbered {
                (
                    Some(Role::ListItem {
                        level: 1,
                        ordered: true,
                    }),
                    rest,
                )
            } else if let Some(rest) = t.strip_prefix("> ") {
                (Some(Role::BlockQuote), rest)
            } else {
                (None, t)
            };
            match role {
                Some(r) => {
                    flush(&mut d, &mut para);
                    d.push_block(story, r, vec![Run::plain(text.to_string())]);
                }
                None => {
                    if !para.is_empty() {
                        para.push(' ');
                    }
                    para.push_str(text);
                }
            }
        }
        flush(&mut d, &mut para);
        d
    }
}

fn visit_ids(b: &Block, seen: &mut impl FnMut(u64)) {
    seen(b.id.0);
    if let Some(t) = &b.table {
        for c in t.rows.iter().flat_map(|r| r.cells.iter()) {
            for cb in &c.blocks {
                visit_ids(cb, seen);
            }
        }
    }
}

fn fix_ids(b: &mut Block, fix: &mut impl FnMut(&mut Block)) {
    fix(b);
    if let Some(t) = &mut b.table {
        for c in t.rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
            for cb in &mut c.blocks {
                fix_ids(cb, fix);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::{find_preset, PageSetup};

    fn setup() -> PageSetup {
        PageSetup::for_preset(&find_preset("A5").unwrap())
    }

    #[test]
    fn typography_fields_default_and_round_trip() {
        // Old files without the new fields still load.
        let old = r#"{"family":"Sans","font_size":11.0}"#;
        let s: ParagraphStyle = serde_json::from_str(old).unwrap();
        assert_eq!(s.family_name, None);
        assert!(s.tabs.is_empty());
        // Defaults are not written out.
        let json = serde_json::to_string(&ParagraphStyle::default()).unwrap();
        assert!(!json.contains("family_name") && !json.contains("tabs"));

        let mut s = ParagraphStyle {
            family_name: Some("Garamond".into()),
            language: Some("de-DE".into()),
            oldstyle_figures: true,
            ..ParagraphStyle::default()
        };
        s.tabs.push(TabStop {
            position: Pt(200.0),
            align: TabAlign::Right,
            leader: TabLeader::Dots,
            decimal: None,
        });
        let back: ParagraphStyle =
            serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back, s);

        let c = CharStyle {
            name: "Spaced".into(),
            tracking: Some(50.0),
            baseline_shift: Some(2.0),
            family_name: Some("Inter".into()),
            ..CharStyle::default()
        };
        let back: CharStyle = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back, c);

        let mut sheet = StyleSheet::book(Pt(10.0));
        sheet.headings[0].family_name = Some("Inter".into());
        sheet.body.family_name = Some("garamond".into());
        sheet.char_styles.push(c);
        sheet.custom.push(NamedStyle {
            name: "x".into(),
            based_on: None,
            next: None,
            style: s,
        });
        assert_eq!(sheet.family_names(), vec!["garamond", "Inter"]);
    }

    #[test]
    fn ids_are_unique_and_stable() {
        let mut d = Document::new(setup(), StyleSheet::book(Pt(10.0)));
        let s = d.add_story();
        let a = d.push_block(s, Role::Paragraph, vec![Run::plain("a")]);
        let b = d.push_block(s, Role::Paragraph, vec![Run::plain("b")]);
        assert_ne!(a, b);
        assert_ne!(a.0, s.0);
    }

    #[test]
    fn simple_markdown_roles() {
        let src = "# Title\n\nFirst line\ncontinues here.\n\n## Part\n- one\n- two\n1. first\n> quoted\n\nLast.";
        let d = Document::from_simple_markdown(setup(), StyleSheet::book(Pt(10.0)), src);
        let roles: Vec<Role> = d.stories[0].blocks.iter().map(|b| b.role).collect();
        assert_eq!(
            roles,
            vec![
                Role::Heading(1),
                Role::Paragraph,
                Role::Heading(2),
                Role::ListItem {
                    level: 1,
                    ordered: false
                },
                Role::ListItem {
                    level: 1,
                    ordered: false
                },
                Role::ListItem {
                    level: 1,
                    ordered: true
                },
                Role::BlockQuote,
                Role::Paragraph,
            ]
        );
        assert_eq!(d.stories[0].blocks[1].text(), "First line continues here.");
    }

    #[test]
    fn assign_ids_fixes_zero_ids_in_tables() {
        let mut d = Document::new(setup(), StyleSheet::book(Pt(10.0)));
        let s = d.add_story();
        let mut b = Block::new(BlockId(0), Role::Table, vec![]);
        b.table = Some(Box::new(Table {
            rows: vec![TableRow {
                cells: vec![TableCell::text("a"), TableCell::text("b")],
                header: true,
            }],
            col_widths: vec![],
        }));
        let id = d.push(s, b);
        d.assign_ids();
        let t = d.block(id).unwrap().table.as_ref().unwrap();
        let a = t.rows[0].cells[0].blocks[0].id;
        let c = t.rows[0].cells[1].blocks[0].id;
        assert!(a.0 > id.0 && c.0 > a.0);
        assert_eq!(d.block(id).unwrap().text(), "a	b");
        assert!(d.fresh() > c.0);
    }

    #[test]
    fn document_round_trips_through_json_shape() {
        let mut d = Document::new(setup(), StyleSheet::book(Pt(10.0)));
        let s = d.add_story();
        let n = d.add_note(NoteKind::Footnote, vec![]);
        d.push_block(s, Role::Paragraph, vec![Run::plain("x"), Run::note_ref(n)]);
        assert_eq!(d.note_number(n), Some(1));
        assert_eq!(d.word_count(), 1);
    }

    #[test]
    fn style_lookup_clamps_heading_levels() {
        let s = StyleSheet::book(Pt(10.0));
        assert_eq!(s.for_role(Role::Heading(9)), &s.headings[5]);
        assert!(s.for_role(Role::Heading(1)).font_size > s.body.font_size);
    }
}
