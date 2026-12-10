//! Frame-and-thread layout (F-05, LAY-01 … LAY-12).
//!
//! The semantic story is poured through text frames generated from the master
//! (one frame per column per page), adding pages until the story ends — the
//! PageMaker "autoflow". The result is a display list per page that both the
//! screen renderer and the PDF writer consume (decision E3).
//!
//! Every block is first *planned* into a list of units (lines, table rows, a
//! figure with its caption) with the places where it may break; placement then
//! pours units into columns, honouring space before/after, keep-with-next,
//! widows and orphans, keep-together, page breaks, footnotes at the foot of the
//! column (LAY-07) and repeated table header rows (LAY-09).
//!
//! Composed paragraphs are cached by (content, style, width), so changing the
//! page size only re-composes paragraphs whose measure changed (LAY-10, LAY-11).

pub mod polish;

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use pm_model::doc::{
    Align as DocAlign, AssetId, Block, BlockId, CharStyle, Document, Family as DocFamily, NoteId,
    NoteKind, ParagraphStyle, Role, Run, StoryId,
};
use pm_model::items::{Fit, ItemId, ItemKind};
use pm_model::page::PageSetup;
use pm_model::units::Pt;
use pm_text::font::Features;
use pm_text::font::{Family, FontBook, Shaped};
use pm_text::paragraph::{
    compose, Align, Leader, Line, ParagraphSpec, TabAlign, TabStop, TextRun, STRIKE, UNDERLINE,
};

pub use pm_text::font::Faces as Fonts;
pub use pm_text::font::FontId;

/// Axis-aligned rectangle in points; origin at the page's top-left trim corner, y down.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn bottom(&self) -> f64 {
        self.y + self.h
    }

    pub fn right(&self) -> f64 {
        self.x + self.w
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }

    fn offset(self, dx: f64, dy: f64) -> Rect {
        Rect {
            x: self.x + dx,
            y: self.y + dy,
            ..self
        }
    }

    fn union(self, o: Rect) -> Rect {
        let x = self.x.min(o.x);
        let y = self.y.min(o.y);
        Rect {
            x,
            y,
            w: self.right().max(o.right()) - x,
            h: self.bottom().max(o.bottom()) - y,
        }
    }
}

/// A run of glyphs to draw. `y` is the baseline.
#[derive(Debug, Clone, PartialEq)]
pub struct GlyphRun {
    pub x: f64,
    pub y: f64,
    pub font: FontId,
    pub size: f64,
    pub shaped: Arc<Shaped>,
    pub color: [u8; 3],
}

/// A filled rectangle: rules, underlines, table borders, code backgrounds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FillRect {
    pub rect: Rect,
    pub color: [u8; 3],
}

/// An image placed on the page, drawn at `rect` and clipped to `clip`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ImageBox {
    pub rect: Rect,
    pub asset: AssetId,
    pub clip: Rect,
}

/// Geometry of a page-item shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShapeKind {
    Rect {
        radius: f64,
    },
    Ellipse,
    /// Line between two corners of the rect (rising = bottom-left to top-right).
    Line {
        rising: bool,
    },
}

/// A filled and/or stroked shape from a page item.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShapeBox {
    pub kind: ShapeKind,
    pub rect: Rect,
    pub fill: Option<[u8; 3]>,
    pub stroke: Option<([u8; 3], f64)>,
}

/// A clickable link area (EXP-03).
#[derive(Debug, Clone, PartialEq)]
pub struct LinkArea {
    pub rect: Rect,
    pub uri: String,
}

/// Where a block landed on a page (hit testing, selection, AI facts).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlockArea {
    pub block: BlockId,
    pub rect: Rect,
}

/// A heading, for PDF bookmarks (EXP-03) and navigation.
#[derive(Debug, Clone, PartialEq)]
pub struct OutlineEntry {
    pub level: u8,
    pub title: String,
    pub page: usize,
    pub y: f64,
    pub block: BlockId,
}

/// A text frame produced by the flow, threaded in story order.
#[derive(Debug, Clone, PartialEq)]
pub struct TextFrame {
    pub rect: Rect,
    /// Position of this frame in its story's thread (0 = first).
    pub thread_index: usize,
    /// True if this is the last frame and text did not fit (only when the page
    /// limit is hit).
    pub overset: bool,
    pub is_last: bool,
    /// The story this frame shows (`None` = the main story on the master).
    pub story: Option<StoryId>,
    /// The page item behind a manual text frame.
    pub item: Option<ItemId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PageLayout {
    pub index: usize,
    pub width: f64,
    pub height: f64,
    pub margins: Rect,
    pub bleed: [f64; 4],
    pub frames: Vec<TextFrame>,
    pub runs: Vec<GlyphRun>,
    pub rects: Vec<FillRect>,
    pub images: Vec<ImageBox>,
    /// Shapes from page items, drawn beneath text.
    pub shapes: Vec<ShapeBox>,
    pub links: Vec<LinkArea>,
    pub blocks: Vec<BlockArea>,
    /// Master-page items: folio first, then the running head (STY-04).
    pub folio: Vec<GlyphRun>,
    /// Page number as counted (also on pages where it is not printed).
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LayoutResult {
    pub pages: Vec<PageLayout>,
    /// Lines that did not fit (only when `max_pages` is reached).
    pub overset_lines: usize,
    pub outline: Vec<OutlineEntry>,
    /// Paragraph lines left alone at the top or bottom of a column (should be 0).
    pub widows_orphans: usize,
    /// Lines that did not fit in the frames of each extra story (LAY-12).
    pub story_overset: Vec<(StoryId, usize)>,
    /// Where each line (unit) of the main story was placed.
    pub lines: Vec<LinePos>,
}

/// A placed line of the main story: block, line index within the block,
/// page, column rectangle and vertical extent (page points).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LinePos {
    pub block: BlockId,
    pub line: usize,
    pub page: usize,
    pub col: Rect,
    pub top: f64,
    pub h: f64,
}

/// Lines of a block set beside a "wrap around" item: lines `from..from+count`
/// lose `cut` points of measure and move right by `dx`.
#[derive(Debug, Clone, Copy, PartialEq)]
struct WrapLines {
    from: usize,
    count: usize,
    cut: f64,
    dx: f64,
}

impl LayoutResult {
    /// The block under a point on a page, if any.
    pub fn block_at(&self, page: usize, x: f64, y: f64) -> Option<BlockId> {
        self.pages
            .get(page)?
            .blocks
            .iter()
            .find(|b| b.rect.contains(x, y))
            .map(|b| b.block)
    }

    /// First page and area of a block.
    pub fn find_block(&self, id: BlockId) -> Option<(usize, Rect)> {
        self.pages.iter().find_map(|p| {
            p.blocks
                .iter()
                .find(|b| b.block == id)
                .map(|b| (p.index, b.rect))
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlowOptions {
    pub max_pages: usize,
    pub folios: bool,
    /// Book title on left pages, current chapter on right pages (STY-04).
    pub running_heads: bool,
}

impl Default for FlowOptions {
    fn default() -> Self {
        FlowOptions {
            max_pages: 5000,
            folios: true,
            running_heads: true,
        }
    }
}

/// Composed-paragraph cache (LAY-10).
#[derive(Default)]
pub struct LayoutCache {
    paragraphs: HashMap<u64, Arc<Vec<Line>>>,
    pub hits: usize,
    pub misses: usize,
    /// Family names styles asked for that the font book lacks (last layout).
    missing: std::collections::BTreeSet<String>,
}

impl LayoutCache {
    /// Font families named in styles but not in the font book during the last
    /// layout; text in them was set in the generic fallback (TYPO-01). The app
    /// shows these in a missing-fonts dialog.
    pub fn missing_fonts(&self) -> Vec<String> {
        self.missing.iter().cloned().collect()
    }

    pub fn len(&self) -> usize {
        self.paragraphs.len()
    }
    pub fn is_empty(&self) -> bool {
        self.paragraphs.is_empty()
    }
}

fn align_of(a: DocAlign) -> Align {
    match a {
        DocAlign::Left => Align::Left,
        DocAlign::Justify => Align::Justify,
        DocAlign::Center => Align::Center,
        DocAlign::Right => Align::Right,
    }
}

/// The family to use: the named one when the book has it (loaded by the app
/// before layout), else the generic one (TYPO-01 missing-font substitution).
fn family_of(fonts: &Fonts, book: &FontBook, f: DocFamily, name: Option<&str>) -> Family {
    if let Some(fam) = name.and_then(|n| book.family(n)) {
        return fam;
    }
    match f {
        DocFamily::Serif => fonts.serif,
        DocFamily::Sans => fonts.sans,
        DocFamily::Mono => fonts.mono,
    }
}

/// Convert a model tab stop to the composer's.
fn tab_of(t: &pm_model::doc::TabStop, language: &str) -> TabStop {
    use pm_model::doc::{TabAlign as A, TabLeader as L};
    TabStop {
        position: t.position.0,
        align: match t.align {
            A::Left => TabAlign::Left,
            A::Center => TabAlign::Center,
            A::Right => TabAlign::Right,
            A::Decimal => TabAlign::Decimal(
                t.decimal
                    .unwrap_or_else(|| pm_text::lang::decimal_separator(language)),
            ),
        },
        leader: match t.leader {
            L::None => Leader::None,
            L::Dots => Leader::Dots,
            L::Dashes => Leader::Dashes,
            L::Underline => Leader::Underline,
        },
    }
}

/// Tag bit marking a link index (otherwise a tag is a note index + 1).
const LINK_TAG: u32 = 1 << 31;

const RULE_DARK: [u8; 3] = [0x33, 0x33, 0x33];
const RULE_LIGHT: [u8; 3] = [0xd4, 0xd4, 0xd4];
const CODE_BG: [u8; 3] = [0xf3, 0xf3, 0xf1];
const PLACEHOLDER: [u8; 3] = [0xe6, 0xe6, 0xe6];
const FURNITURE: [u8; 3] = [0x70, 0x70, 0x70];

fn ordinal_marker(n: u32, level: u8) -> String {
    match (level.max(1) - 1) % 3 {
        0 => format!("{n}."),
        1 => {
            let mut s = String::new();
            let mut k = n.max(1);
            while k > 0 {
                k -= 1;
                s.insert(0, (b'a' + (k % 26) as u8) as char);
                k /= 26;
            }
            format!("{s}.")
        }
        _ => format!("{}.", roman(n)),
    }
}

fn roman(mut n: u32) -> String {
    const T: [(u32, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut s = String::new();
    for (v, r) in T {
        while n >= v {
            s.push_str(r);
            n -= v;
        }
    }
    s
}

/// Everything planning needs that stays fixed for one layout pass.
struct Ctx<'a> {
    doc: &'a Document,
    book: &'a FontBook,
    fonts: &'a Fonts,
    /// Note id → (tag index, display number).
    note_tags: HashMap<NoteId, (u32, usize)>,
    /// Tag index - 1 → note id.
    tag_notes: Vec<NoteId>,
    width: f64,
    col_height: f64,
    /// Blocks whose lines run beside a wrap-around item.
    wraps: HashMap<BlockId, WrapLines>,
    /// The block being planned (for `wraps`).
    cur_block: std::cell::Cell<Option<BlockId>>,
}

impl Ctx<'_> {
    fn ascent(&self, family: Family, size: f64) -> f64 {
        let f = self.book.get(family.regular);
        size * f.ascender as f64 / f.units_per_em as f64
    }

    fn text_run(
        &self,
        run: &Run,
        style: &ParagraphStyle,
        family: Family,
        links: &mut Vec<String>,
        missing: &mut Vec<String>,
    ) -> TextRun {
        let cs: Option<&CharStyle> = run
            .char_style
            .as_deref()
            .and_then(|n| self.doc.styles.char_style(n));
        let e = run.emphasis;
        let fam = if e.code {
            self.fonts.mono
        } else if let Some(c) = cs {
            // A named family that is missing falls back to the char style's
            // generic family, else the paragraph's family.
            let base = c
                .family
                .map(|f| family_of(self.fonts, self.book, f, None))
                .unwrap_or(family);
            match c.family_name.as_deref() {
                Some(n) => self.book.family(n).unwrap_or_else(|| {
                    missing.push(n.to_string());
                    base
                }),
                None => base,
            }
        } else {
            family
        };
        let bold = cs.and_then(|c| c.bold).unwrap_or(e.bold || style.bold);
        let italic = cs
            .and_then(|c| c.italic)
            .unwrap_or(e.italic || style.italic);
        let small_caps = cs.and_then(|c| c.small_caps).unwrap_or(e.small_caps);
        let mut t = TextRun::new(run.text.clone(), fam.pick(italic, bold));
        t.color = cs.and_then(|c| c.color).unwrap_or(style.color);
        t.scale = cs.and_then(|c| c.scale).map(f64::from).unwrap_or(1.0);
        t.tracking = cs.and_then(|c| c.tracking).unwrap_or(style.tracking).into();
        if cs
            .and_then(|c| c.oldstyle_figures)
            .unwrap_or(style.oldstyle_figures)
        {
            t.features = t.features.with(Features::OLDSTYLE_FIGURES);
        }
        if small_caps {
            t.set_small_caps(self.book);
        }
        if e.superscript {
            t.scale *= 0.65;
            t.rise = 0.35;
        } else if e.subscript {
            t.scale *= 0.65;
            t.rise = -0.15;
        }
        if e.underline {
            t.deco |= UNDERLINE;
        }
        if e.strike {
            t.deco |= STRIKE;
        }
        if let Some(shift) = cs.and_then(|c| c.baseline_shift) {
            // Points → ems of the paragraph size, on top of super/subscript.
            t.rise += shift as f64 / style.font_size.0.max(1.0);
        }
        if let Some(note) = run.note {
            let (tag, number) = self.note_tags.get(&note).copied().unwrap_or((0, 0));
            t.text = if number > 0 {
                format!("{number}{}", run.text)
            } else {
                format!("*{}", run.text)
            };
            t.scale = 0.65;
            t.rise = 0.35;
            t.tag = tag;
        } else if let Some(uri) = &run.link {
            links.push(uri.clone());
            t.tag = LINK_TAG | (links.len() as u32 - 1);
        }
        t
    }

    /// Compose (or fetch) a paragraph.
    /// Compose with the first `n` lines set to `narrow` (drop caps).
    /// Compose with the first `widths.len()` lines at the given measures and
    /// the rest at `width`.
    fn compose_widths(
        &self,
        cache: &mut LayoutCache,
        spec: &ParagraphSpec,
        width: f64,
        widths: &[f64],
    ) -> Arc<Vec<Line>> {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        // pm-text hashes every field that affects composition.
        spec.hash(&mut h);
        width.to_bits().hash(&mut h);
        if !widths.is_empty() {
            widths.len().hash(&mut h);
            for w in widths {
                w.to_bits().hash(&mut h);
            }
        }
        let key = h.finish();
        if let Some(l) = cache.paragraphs.get(&key) {
            cache.hits += 1;
            return l.clone();
        }
        cache.misses += 1;
        let lines = Arc::new(compose(self.book, spec, &|i| {
            widths.get(i).copied().unwrap_or(width)
        }));
        cache.paragraphs.insert(key, lines.clone());
        lines
    }

    /// Plan a text paragraph into line units.
    #[allow(clippy::too_many_arguments)]
    fn text_units(
        &self,
        cache: &mut LayoutCache,
        runs: &[Run],
        style: &ParagraphStyle,
        first_line_indent: f64,
        left_indent: f64,
        marker: Option<String>,
        width: f64,
        dx: f64,
        background: Option<[u8; 3]>,
    ) -> Vec<Unit> {
        self.text_units_cap(
            cache,
            runs,
            style,
            first_line_indent,
            left_indent,
            marker,
            width,
            dx,
            background,
            0,
        )
    }

    /// [`Self::text_units`] with an optional drop cap spanning `cap_lines` lines
    /// (MAN-04): the first letter is set large in the margin of those lines.
    #[allow(clippy::too_many_arguments)]
    fn text_units_cap(
        &self,
        cache: &mut LayoutCache,
        runs: &[Run],
        style: &ParagraphStyle,
        first_line_indent: f64,
        left_indent: f64,
        marker: Option<String>,
        width: f64,
        dx: f64,
        background: Option<[u8; 3]>,
        cap_lines: u8,
    ) -> Vec<Unit> {
        let name = style.family_name.as_deref();
        let family = family_of(self.fonts, self.book, style.family, name);
        let mut missing = Vec::new();
        if let Some(n) = name.filter(|n| self.book.family(n).is_none()) {
            missing.push(n.to_string());
        }
        let mut links = Vec::new();
        // Drop cap: take the first letter (with any opening quote) out of the text.
        let mut cap: Option<(String, FontId)> = None;
        let mut owned: Vec<Run>;
        let runs = if cap_lines >= 2 {
            owned = runs.to_vec();
            if let Some(r) = owned.iter_mut().find(|r| !r.text.trim().is_empty()) {
                let t = r.text.trim_start().to_string();
                let mut end = 0;
                for (i, c) in t.char_indices() {
                    end = i + c.len_utf8();
                    if c.is_alphanumeric() {
                        break;
                    }
                }
                if end > 0 {
                    let font = family.pick(r.emphasis.italic || style.italic, false);
                    cap = Some((t[..end].to_string(), font));
                    r.text = t[end..].to_string();
                }
            }
            &owned[..]
        } else {
            runs
        };
        let mut text_runs: Vec<TextRun> = runs
            .iter()
            .map(|r| self.text_run(r, style, family, &mut links, &mut missing))
            .collect();
        cache.missing.extend(missing);
        if text_runs.iter().all(|r| r.text.trim().is_empty()) {
            // An empty paragraph still takes a line (blank line in the source).
            text_runs = vec![TextRun::new(" ", family.regular)];
        }
        let language = style
            .language
            .clone()
            .filter(|l| !l.trim().is_empty())
            .or_else(|| Some(self.doc.meta.language.clone()).filter(|l| !l.trim().is_empty()))
            .unwrap_or_else(|| "en".to_string());
        let spec = ParagraphSpec {
            looseness: style.looseness,
            runs: text_runs,
            size: style.font_size.0,
            align: align_of(style.align),
            first_line_indent,
            left_indent,
            hyphenate: style.hyphenate,
            marker: marker.map(|m| {
                let mut t = TextRun::new(m, family.pick(false, style.bold));
                t.color = style.color;
                t
            }),
            tabs: style.tabs.iter().map(|t| tab_of(t, &language)).collect(),
            language,
        };
        let measure = (width - style.right_indent.0).max(1.0);
        let leading = style.leading.0;
        let baseline = self.ascent(family, style.font_size.0);
        // Size the cap so its cap height spans `cap_lines` lines of text.
        let cap = cap.map(|(text, font)| {
            let f = self.book.get(font);
            let ratio = (f.cap_height.max(1) as f64 / f.units_per_em as f64).max(0.5);
            let body_cap = style.font_size.0 * ratio;
            let size = ((cap_lines as f64 - 1.0) * leading + body_cap) / ratio;
            let shaped = self.book.shape(font, &text);
            let w = f.to_pt(shaped.advance, size) + style.font_size.0 * 0.25;
            (shaped, font, size, w)
        });
        let n_narrow = if cap.is_some() { cap_lines as usize } else { 0 };
        let cap_w = cap.as_ref().map_or(0.0, |c| c.3);
        // Per-line measure and shift: drop cap lines, and lines beside a
        // wrap-around item (LAY-20).
        let wrap = self
            .cur_block
            .get()
            .and_then(|b| self.wraps.get(&b))
            .copied();
        let shift = |i: usize| -> (f64, f64) {
            let mut cut = 0.0;
            let mut dx = 0.0;
            if i < n_narrow {
                cut += cap_w;
                dx += cap_w;
            }
            if let Some(w) = wrap {
                if i >= w.from && i < w.from + w.count {
                    cut += w.cut;
                    dx += w.dx;
                }
            }
            (cut, dx)
        };
        let k = n_narrow.max(wrap.map_or(0, |w| w.from + w.count));
        let widths: Vec<f64> = (0..k).map(|i| (measure - shift(i).0).max(1.0)).collect();
        let lines = self.compose_widths(cache, &spec, measure, &widths);
        let links = Arc::new(links);
        let mut units = (0..lines.len())
            .map(|idx| {
                let notes = lines[idx]
                    .fragments
                    .iter()
                    .filter(|f| f.tag != 0 && f.tag & LINK_TAG == 0)
                    .filter_map(|f| self.tag_notes.get(f.tag as usize - 1).copied())
                    .collect();
                let mut pieces = Vec::with_capacity(2);
                if let Some(bg) = background {
                    pieces.push(Piece::Fill(FillRect {
                        rect: Rect {
                            x: dx + left_indent - style.font_size.0 * 0.6,
                            y: 0.0,
                            w: width - left_indent + style.font_size.0 * 0.6,
                            h: leading,
                        },
                        color: bg,
                    }));
                }
                if let (0, Some((shaped, font, size, _))) = (idx, &cap) {
                    let frag = pm_text::paragraph::Fragment {
                        x: left_indent,
                        font: *font,
                        size: *size,
                        shaped: shaped.clone(),
                        rise: 0.0,
                        color: style.color,
                        deco: 0,
                        tag: 0,
                    };
                    pieces.push(Piece::Line {
                        lines: Arc::new(vec![Line {
                            fragments: vec![frag],
                            width: cap_w,
                            ratio: 0.0,
                            hyphenated: false,
                        }]),
                        idx: 0,
                        dx,
                        baseline: baseline + (cap_lines as f64 - 1.0) * leading,
                        links: Arc::new(Vec::new()),
                    });
                }
                pieces.push(Piece::Line {
                    lines: lines.clone(),
                    idx,
                    dx: dx + shift(idx).1,
                    baseline,
                    links: links.clone(),
                });
                Unit {
                    h: leading,
                    slack: (leading - baseline).max(0.0),
                    pieces,
                    notes,
                }
            })
            .collect::<Vec<Unit>>();
        // A paragraph shorter than its drop cap still makes room for the
        // whole cap, so the next paragraph does not run into it.
        if n_narrow > units.len() {
            let extra = (n_narrow - units.len()) as f64 * leading;
            if let Some(last) = units.last_mut() {
                last.h += extra;
                last.slack = 0.0;
            }
        }
        units
    }
}

/// Something drawn as part of a unit, relative to the unit's top-left corner.
#[derive(Debug, Clone)]
enum Piece {
    Line {
        lines: Arc<Vec<Line>>,
        idx: usize,
        dx: f64,
        baseline: f64,
        links: Arc<Vec<String>>,
    },
    Image(ImageBox),
    Fill(FillRect),
}

/// An unbreakable slice of a block: a line, a table row, a figure.
#[derive(Debug, Clone)]
struct Unit {
    h: f64,
    /// Space at the bottom of the unit that may hang into the margin (descenders).
    slack: f64,
    pieces: Vec<Piece>,
    /// Footnotes referenced in this unit.
    notes: Vec<NoteId>,
}

/// A block ready for placement.
struct Plan {
    block: BlockId,
    units: Vec<Unit>,
    /// `breakable[i]`: a frame break is allowed after unit `i`.
    breakable: Vec<bool>,
    space_before: f64,
    space_after: f64,
    keep_with_next: bool,
    break_before: bool,
    page_break: bool,
    /// Start on a right-hand page (chapter openers).
    start_recto: bool,
    /// Space kept above the block at the top of a page (chapter sink).
    sink: f64,
    /// Units repeated at the top of each continuation frame (table header rows).
    repeat: Vec<Unit>,
    heading: Option<(u8, String)>,
    /// Paragraph text (widow/orphan statistics apply).
    is_text: bool,
}

impl Plan {
    fn empty(block: BlockId) -> Plan {
        Plan {
            block,
            units: Vec::new(),
            breakable: Vec::new(),
            space_before: 0.0,
            space_after: 0.0,
            keep_with_next: false,
            break_before: false,
            page_break: false,
            start_recto: false,
            sink: 0.0,
            repeat: Vec::new(),
            heading: None,
            is_text: false,
        }
    }

    /// Height of the smallest chunk that may start a frame.
    fn first_chunk_height(&self) -> f64 {
        let mut h = 0.0;
        for (i, u) in self.units.iter().enumerate() {
            h += u.h;
            if self.breakable.get(i).copied().unwrap_or(true) {
                return h - u.slack;
            }
        }
        h
    }
}

/// Break opportunities for a paragraph of `n` lines with widow/orphan control.
fn paragraph_breaks(n: usize, orphans: usize, widows: usize, keep_together: bool) -> Vec<bool> {
    (0..n)
        .map(|i| {
            let before = i + 1;
            let after = n - before;
            !keep_together && after > 0 && before >= orphans.min(n) && after >= widows.min(n)
        })
        .collect()
}

#[derive(Default)]
struct ListState {
    counters: [u32; 10],
    ordered: [bool; 10],
    last_level: u8,
}

fn plan_blocks(ctx: &Ctx, cache: &mut LayoutCache, blocks: &[Block]) -> Vec<Plan> {
    let styles = &ctx.doc.styles;
    let mut plans = Vec::with_capacity(blocks.len());
    let mut lists = ListState::default();
    for (bi, block) in blocks.iter().enumerate() {
        ctx.cur_block.set(Some(block.id));
        let style = styles.for_block(block);
        // The block before, skipping notes kept out of print and a chapter's
        // subtitle or epigraph: the first paragraph of a chapter still opens it.
        let prev = blocks[..bi]
            .iter()
            .rev()
            .find(|b| !b.hidden && !pm_model::stylepack::is_opening_matter(b.style.as_deref()))
            .map(|b| b.role);
        let is_list = |r: Option<Role>| matches!(r, Some(Role::ListItem { .. }));
        let mut plan = Plan::empty(block.id);
        plan.space_before = style.space_before.0;
        plan.space_after = style.space_after.0;
        plan.keep_with_next = style.keep_with_next;
        plan.break_before = style.break_before || style.start_recto;
        plan.start_recto = style.start_recto;
        plan.sink = style.sink.0;
        if block.hidden {
            // Editorial notes stay in the document but are not printed.
            plans.push(plan);
            continue;
        }
        let width = ctx.width;
        match block.role {
            Role::PageBreak => {
                plan.page_break = true;
            }
            Role::SceneBreak => {
                // The ornament, centred, with a line of air above and below.
                let body = &styles.body;
                let orn = ParagraphStyle {
                    align: pm_model::doc::Align::Center,
                    first_line_indent: Pt::ZERO,
                    hyphenate: false,
                    ..body.clone()
                };
                plan.units = ctx.text_units(
                    cache,
                    &[Run::plain(ctx.doc.scene_break.clone())],
                    &orn,
                    0.0,
                    0.0,
                    None,
                    width,
                    0.0,
                    None,
                );
                plan.breakable = vec![false; plan.units.len()];
                plan.space_before = body.leading.0 * 0.6;
                plan.space_after = body.leading.0 * 0.6;
            }
            Role::Table => {
                if let Some(t) = &block.table {
                    plan_table(ctx, cache, t, &mut plan);
                }
                plan.space_before = styles.body.leading.0 * 0.6;
                plan.space_after = styles.body.leading.0 * 0.6;
            }
            Role::Figure => {
                plan_figure(ctx, cache, block, &mut plan);
            }
            Role::ListItem { level, ordered } => {
                let level = level.clamp(1, 9);
                if !is_list(prev) {
                    lists = ListState::default();
                }
                let l = level as usize;
                if level > lists.last_level {
                    for c in &mut lists.counters[l..] {
                        *c = 0;
                    }
                }
                for c in &mut lists.counters[l + 1..] {
                    *c = 0;
                }
                if lists.ordered[l] != ordered {
                    // Switching between bullets and numbers starts a new list.
                    lists.counters[l] = 0;
                    lists.ordered[l] = ordered;
                }
                if let Some(start) = block.list_start {
                    lists.counters[l] = start.saturating_sub(1);
                }
                lists.counters[l] += 1;
                lists.last_level = level;
                let marker = if ordered {
                    ordinal_marker(lists.counters[l], level)
                } else {
                    match level % 2 {
                        1 => "•".to_string(),
                        _ => "–".to_string(),
                    }
                };
                let indent = style.left_indent.0 * level as f64;
                plan.units = ctx.text_units(
                    cache,
                    &block.runs,
                    style,
                    0.0,
                    indent,
                    Some(marker),
                    width,
                    0.0,
                    None,
                );
                plan.breakable = paragraph_breaks(
                    plan.units.len(),
                    style.orphans as usize,
                    style.widows as usize,
                    style.keep_together,
                );
                plan.is_text = true;
                // A list gets a little air above and below the group as a whole.
                if !is_list(prev) {
                    plan.space_before += style.leading.0 * 0.35;
                }
                if !is_list(blocks.get(bi + 1).map(|b| b.role)) {
                    plan.space_after += style.leading.0 * 0.35;
                }
            }
            Role::Code => {
                plan.units = ctx.text_units(
                    cache,
                    &block.runs,
                    style,
                    0.0,
                    style.left_indent.0,
                    None,
                    width,
                    0.0,
                    Some(CODE_BG),
                );
                plan.breakable = paragraph_breaks(plan.units.len(), 2, 2, style.keep_together);
            }
            _ => {
                // Following typographic convention, the first paragraph after a
                // heading, list, quote or figure is not indented.
                let body_like = pm_model::stylepack::is_body_like(block.style.as_deref());
                let indent = if block.role == Role::Paragraph
                    && body_like
                    && prev != Some(Role::Paragraph)
                {
                    0.0
                } else {
                    style.first_line_indent.0
                };
                // Drop cap on the first paragraph after a heading that asks for one.
                let cap_lines = match prev.filter(|_| block.role == Role::Paragraph && body_like) {
                    Some(r @ Role::Heading(_)) => styles.for_role(r).drop_cap_lines,
                    _ => 0,
                };
                let indent = if cap_lines >= 2 { 0.0 } else { indent };
                plan.units = ctx.text_units_cap(
                    cache,
                    &block.runs,
                    style,
                    indent,
                    style.left_indent.0,
                    None,
                    width,
                    0.0,
                    None,
                    cap_lines,
                );
                if cap_lines >= 2 {
                    // Keep the lines beside the cap together.
                    let n = plan.units.len();
                    plan.breakable = paragraph_breaks(
                        n,
                        style.orphans as usize,
                        style.widows as usize,
                        style.keep_together,
                    );
                    for b in plan
                        .breakable
                        .iter_mut()
                        .take((cap_lines as usize).min(n).saturating_sub(1))
                    {
                        *b = false;
                    }
                    plan.is_text = true;
                    plans.push(plan);
                    continue;
                }
                plan.breakable = paragraph_breaks(
                    plan.units.len(),
                    style.orphans as usize,
                    style.widows as usize,
                    style.keep_together || block.role.is_heading(),
                );
                plan.is_text = !block.role.is_heading();
                if let Role::Heading(l) = block.role {
                    plan.heading = Some((l, block.text()));
                }
            }
        }
        plans.push(plan);
    }
    plans
}

fn plan_figure(ctx: &Ctx, cache: &mut LayoutCache, block: &Block, plan: &mut Plan) {
    let styles = &ctx.doc.styles;
    let cap_style = &styles.caption;
    let Some(fig) = &block.figure else {
        return;
    };
    let width = ctx.width;
    let w_frac = (fig.width as f64).clamp(0.1, 1.0);
    let mut w = width * w_frac;
    let (pw, ph) = ctx
        .doc
        .asset(fig.asset)
        .map(|a| (a.width_px.max(1) as f64, a.height_px.max(1) as f64))
        .unwrap_or((4.0, 3.0));
    let mut h = w * ph / pw;
    // Caption first, so the image can shrink to leave room for it.
    let caption: Vec<Unit> = if block.runs.iter().any(|r| !r.text.trim().is_empty()) {
        ctx.text_units(
            cache,
            &block.runs,
            cap_style,
            0.0,
            0.0,
            None,
            width,
            0.0,
            None,
        )
    } else {
        Vec::new()
    };
    let cap_h: f64 = caption.iter().map(|u| u.h).sum();
    let gap = if caption.is_empty() {
        0.0
    } else {
        cap_style.space_before.0.max(3.0)
    };
    let max_h = (ctx.col_height * 0.8 - cap_h - gap).max(ctx.col_height * 0.25);
    if h > max_h {
        w *= max_h / h;
        h = max_h;
    }
    let x = (width - w) / 2.0;
    let mut pieces = vec![if ctx.doc.asset(fig.asset).is_some() {
        Piece::Image(ImageBox {
            rect: Rect { x, y: 0.0, w, h },
            asset: fig.asset,
            clip: Rect { x, y: 0.0, w, h },
        })
    } else {
        Piece::Fill(FillRect {
            rect: Rect { x, y: 0.0, w, h },
            color: PLACEHOLDER,
        })
    }];
    let mut y = h + gap;
    let mut notes = Vec::new();
    for u in caption {
        for p in u.pieces {
            pieces.push(shift_piece(p, 0.0, y));
        }
        notes.extend(u.notes);
        y += u.h;
    }
    plan.units = vec![Unit {
        h: y,
        slack: 0.0,
        pieces,
        notes,
    }];
    plan.breakable = vec![false];
    plan.space_before = styles.body.leading.0 * 0.6;
    plan.space_after = cap_style.space_after.0.max(styles.body.leading.0 * 0.6);
}

fn shift_piece(p: Piece, dx: f64, dy: f64) -> Piece {
    match p {
        Piece::Line {
            lines,
            idx,
            dx: x,
            baseline,
            links,
        } => Piece::Line {
            lines,
            idx,
            dx: x + dx,
            baseline: baseline + dy,
            links,
        },
        Piece::Image(mut i) => {
            i.rect = i.rect.offset(dx, dy);
            i.clip = i.clip.offset(dx, dy);
            Piece::Image(i)
        }
        Piece::Fill(mut f) => {
            f.rect = f.rect.offset(dx, dy);
            Piece::Fill(f)
        }
    }
}

/// Natural and minimum widths of a cell's text in points.
fn measure_cell(ctx: &Ctx, cell: &pm_model::doc::TableCell, style: &ParagraphStyle) -> (f64, f64) {
    let font = family_of(
        ctx.fonts,
        ctx.book,
        style.family,
        style.family_name.as_deref(),
    )
    .regular;
    let f = ctx.book.get(font);
    let size = style.font_size.0;
    let space = f.to_pt(ctx.book.shape(font, " ").advance, size);
    let mut natural: f64 = 0.0;
    let mut min: f64 = 0.0;
    for b in &cell.blocks {
        let text = b.text();
        let mut line = 0.0;
        for w in text.split_whitespace() {
            let ww = f.to_pt(ctx.book.shape(font, w).advance, size);
            min = min.max(ww.min(size * 8.0));
            line += ww + space;
        }
        natural = natural.max(line);
    }
    (natural, min)
}

fn plan_table(ctx: &Ctx, cache: &mut LayoutCache, t: &pm_model::doc::Table, plan: &mut Plan) {
    let ncols = t.columns();
    if ncols == 0 {
        return;
    }
    let style = &ctx.doc.styles.table_cell;
    let pad_x = style.font_size.0 * 0.5;
    let pad_y = style.font_size.0 * 0.35;
    let avail = ctx.width;
    // Column widths: explicit relative widths, else from content (LAY-09).
    let mut widths = vec![0.0f64; ncols];
    if t.col_widths.len() == ncols && t.col_widths.iter().all(|w| *w > 0.0) {
        let sum: f64 = t.col_widths.iter().map(|w| *w as f64).sum();
        for (i, w) in t.col_widths.iter().enumerate() {
            widths[i] = avail * *w as f64 / sum;
        }
    } else {
        let mut nat = vec![0.0f64; ncols];
        let mut min = vec![0.0f64; ncols];
        for row in &t.rows {
            let mut c = 0;
            for cell in &row.cells {
                if c >= ncols {
                    break;
                }
                if cell.colspan <= 1 {
                    let (n, m) = measure_cell(ctx, cell, style);
                    nat[c] = nat[c].max(n + 2.0 * pad_x);
                    min[c] = min[c].max(m + 2.0 * pad_x);
                }
                c += cell.colspan.max(1) as usize;
            }
        }
        for i in 0..ncols {
            nat[i] = nat[i].max(min[i]).max(style.font_size.0 * 2.0);
            min[i] = min[i].max(style.font_size.0 * 1.5);
        }
        let sum_nat: f64 = nat.iter().sum();
        let sum_min: f64 = min.iter().sum();
        if sum_nat <= avail {
            for i in 0..ncols {
                widths[i] = nat[i] * avail / sum_nat;
            }
        } else if sum_min >= avail {
            for i in 0..ncols {
                widths[i] = min[i] * avail / sum_min;
            }
        } else {
            let extra = avail - sum_min;
            let flex: f64 = (0..ncols).map(|i| nat[i] - min[i]).sum::<f64>().max(1e-9);
            for i in 0..ncols {
                widths[i] = min[i] + extra * (nat[i] - min[i]) / flex;
            }
        }
    }
    let xs: Vec<f64> = widths
        .iter()
        .scan(0.0, |acc, w| {
            let x = *acc;
            *acc += w;
            Some(x)
        })
        .collect();

    let header_style = ParagraphStyle {
        bold: true,
        ..style.clone()
    };
    let nrows = t.rows.len();
    let header_rows = t.rows.iter().take_while(|r| r.header).count();
    for (ri, row) in t.rows.iter().enumerate() {
        let st = if row.header { &header_style } else { style };
        let mut pieces = Vec::new();
        let mut notes = Vec::new();
        let mut row_h: f64 = 0.0;
        let mut c = 0;
        for cell in &row.cells {
            if c >= ncols {
                break;
            }
            let span = (cell.colspan.max(1) as usize).min(ncols - c);
            let cw: f64 = widths[c..c + span].iter().sum();
            let inner = (cw - 2.0 * pad_x).max(4.0);
            let mut y = pad_y;
            for b in &cell.blocks {
                let bs = if row.header { &header_style } else { st };
                for u in ctx.text_units(cache, &b.runs, bs, 0.0, 0.0, None, inner, 0.0, None) {
                    for p in u.pieces {
                        pieces.push(shift_piece(p, xs[c] + pad_x, y));
                    }
                    notes.extend(u.notes);
                    y += u.h;
                }
            }
            row_h = row_h.max(y + pad_y);
            c += span;
        }
        let rule = |y: f64, h: f64, color: [u8; 3]| {
            Piece::Fill(FillRect {
                rect: Rect {
                    x: 0.0,
                    y,
                    w: avail,
                    h,
                },
                color,
            })
        };
        if ri == 0 {
            pieces.push(rule(0.0, 0.8, RULE_DARK));
        }
        let last = ri + 1 == nrows;
        if last {
            pieces.push(rule(row_h - 0.8, 0.8, RULE_DARK));
        } else if row.header && !t.rows[ri + 1].header {
            pieces.push(rule(row_h - 0.5, 0.5, RULE_DARK));
        } else {
            pieces.push(rule(row_h - 0.25, 0.25, RULE_LIGHT));
        }
        let unit = Unit {
            h: row_h,
            slack: 0.0,
            pieces,
            notes,
        };
        if ri < header_rows {
            let mut rep = unit.clone();
            if ri == 0 {
                // The repeated header keeps its top rule; strip nothing.
                rep.notes.clear();
            }
            plan.repeat.push(rep);
        }
        plan.units.push(unit);
    }
    // Break between rows, but never right after the header rows.
    plan.breakable = (0..plan.units.len())
        .map(|i| i + 1 < plan.units.len() && i + 1 > header_rows)
        .collect();
}

/// Column rectangles for a page, from the document's page setup (the master).
pub fn columns_for_page(setup: &PageSetup, index: usize) -> Vec<Rect> {
    let m = setup.page_margins(index);
    let x0 = m.left.0;
    let y0 = m.top.0;
    let w = (setup.size.width - m.left - m.right).0.max(1.0);
    let h = (setup.size.height - m.top - m.bottom).0.max(1.0);
    let n = setup.columns.max(1) as f64;
    let g = setup.gutter.0;
    let cw = ((w - g * (n - 1.0)) / n).max(1.0);
    (0..setup.columns.max(1))
        .map(|c| Rect {
            x: x0 + c as f64 * (cw + g),
            y: y0,
            w: cw,
            h,
        })
        .collect()
}

struct Cursor {
    page: usize,
    col: usize,
    /// Distance used from the top of the current column.
    used: f64,
    /// True until something is placed in the current column.
    fresh: bool,
    thread: usize,
    /// Footnotes waiting for the foot of the current column.
    foot: Vec<NoteId>,
    foot_h: f64,
}

struct Placer<'a> {
    ctx: &'a Ctx<'a>,
    setup: &'a PageSetup,
    pages: Vec<PageLayout>,
    cur: Cursor,
    note_plans: HashMap<NoteId, Vec<Unit>>,
    note_gap: f64,
    sep_h: f64,
    outline: Vec<OutlineEntry>,
    last_filled: Option<(usize, usize)>,
    max_pages: usize,
    overset: bool,
    widows_orphans: usize,
    /// Fixed thread of (page, frame index) for manual text frames; `None` =
    /// autoflow through master frames, adding pages.
    fixed: Option<Vec<(usize, usize)>>,
    fixed_pos: usize,
    story_overset: Vec<(StoryId, usize)>,
    /// Text-wrap obstacles (LAY-20): page, area (standoff included), item.
    obstacles: Vec<(usize, Rect, ItemId)>,
    /// Where each line of the main story went.
    line_log: Vec<LinePos>,
    /// Log lines (main story only).
    log_lines: bool,
}

impl Placer<'_> {
    fn new_page(&mut self) {
        let setup = self.setup;
        let index = self.pages.len();
        let m = setup.page_margins(index);
        let b = setup.page_bleed(index);
        let frames = columns_for_page(setup, index)
            .iter()
            .map(|r| TextFrame {
                rect: *r,
                thread_index: 0,
                overset: false,
                is_last: false,
                story: None,
                item: None,
            })
            .collect();
        self.pages.push(PageLayout {
            index,
            width: setup.size.width.0,
            height: setup.size.height.0,
            margins: Rect {
                x: m.left.0,
                y: m.top.0,
                w: (setup.size.width - m.left - m.right).0,
                h: (setup.size.height - m.top - m.bottom).0,
            },
            bleed: [b.top.0, b.right.0, b.bottom.0, b.left.0],
            frames,
            label: String::new(),
            runs: Vec::new(),
            rects: Vec::new(),
            images: Vec::new(),
            shapes: Vec::new(),
            links: Vec::new(),
            blocks: Vec::new(),
            folio: Vec::new(),
        });
    }

    fn rect(&self) -> Rect {
        self.pages[self.cur.page].frames[self.cur.col].rect
    }

    /// Bottom of the lowest obstacle that a line spanning `y..y + h` (absolute)
    /// in column `col` would collide with (jump-over wrap).
    fn obstacle_below(&self, col: Rect, y: f64, h: f64) -> Option<f64> {
        let own = self.pages[self.cur.page].frames[self.cur.col].item;
        self.obstacles
            .iter()
            .filter(|(p, r, id)| {
                *p == self.cur.page
                    && Some(*id) != own
                    && r.x < col.right()
                    && r.right() > col.x
                    && r.y < y + h
                    && r.bottom() > y
            })
            .map(|(_, r, _)| r.bottom())
            .reduce(f64::max)
    }

    fn note_height(&self, notes: &[NoteId], already: usize) -> f64 {
        let mut h = 0.0;
        let mut count = already;
        for n in notes {
            if let Some(units) = self.note_plans.get(n) {
                if count == 0 {
                    h += self.sep_h;
                } else {
                    h += self.note_gap;
                }
                h += units.iter().map(|u| u.h).sum::<f64>();
                count += 1;
            }
        }
        h
    }

    /// Footnotes in `notes` not yet queued in this column.
    fn new_notes(&self, notes: &[NoteId]) -> Vec<NoteId> {
        notes
            .iter()
            .filter(|n| !self.cur.foot.contains(n) && self.note_plans.contains_key(n))
            .copied()
            .collect()
    }

    fn flush_footnotes(&mut self) {
        if self.cur.foot.is_empty() {
            return;
        }
        let rect = self.rect();
        let mut y = rect.bottom() - self.cur.foot_h;
        let page = self.cur.page;
        // Separator rule: a third of the column, a hairline above the notes.
        self.pages[page].rects.push(FillRect {
            rect: Rect {
                x: rect.x,
                y: y + self.sep_h * 0.45,
                w: rect.w / 3.0,
                h: 0.4,
            },
            color: RULE_DARK,
        });
        y += self.sep_h;
        let notes = std::mem::take(&mut self.cur.foot);
        for (k, n) in notes.iter().enumerate() {
            if k > 0 {
                y += self.note_gap;
            }
            let units = self.note_plans.get(n).cloned().unwrap_or_default();
            for u in &units {
                self.emit(u, rect.x, y, None);
                y += u.h;
            }
        }
        self.cur.foot_h = 0.0;
    }

    /// Move to the next frame in the thread. Returns false at the page limit.
    fn advance(&mut self) -> bool {
        self.flush_footnotes();
        if let Some(f) = &self.fixed {
            if self.fixed_pos + 1 >= f.len() {
                self.overset = true;
                return false;
            }
            self.fixed_pos += 1;
            let (p, c) = f[self.fixed_pos];
            self.cur.page = p;
            self.cur.col = c;
            self.cur.used = 0.0;
            self.cur.fresh = true;
            self.cur.thread += 1;
            return true;
        }
        self.cur.col += 1;
        self.cur.used = 0.0;
        self.cur.fresh = true;
        self.cur.thread += 1;
        if self.cur.col >= self.pages[self.cur.page].frames.len() {
            if self.pages.len() >= self.max_pages {
                self.cur.col -= 1;
                self.overset = true;
                return false;
            }
            self.new_page();
            self.cur.page += 1;
            self.cur.col = 0;
        }
        true
    }

    fn new_page_start(&mut self) -> bool {
        if self.fixed.is_some() {
            // In a manual thread a page break moves to the next frame.
            return self.cur.fresh || self.advance();
        }
        let page_empty =
            self.pages[self.cur.page].blocks.is_empty() && self.cur.col == 0 && self.cur.fresh;
        if page_empty {
            return true;
        }
        let page = self.cur.page;
        loop {
            if !self.advance() {
                return false;
            }
            if self.cur.page != page {
                return true;
            }
        }
    }

    fn emit(&mut self, u: &Unit, x: f64, top: f64, block: Option<BlockId>) {
        let book = self.ctx.book;
        let page = &mut self.pages[self.cur.page];
        let mut area: Option<Rect> = None;
        for p in &u.pieces {
            match p {
                Piece::Line {
                    lines,
                    idx,
                    dx,
                    baseline,
                    links,
                } => {
                    let line = &lines[*idx];
                    let base = top + baseline;
                    let mut deco_span: Option<(f64, f64, u8, f64, [u8; 3])> = None;
                    let mut link_span: Option<(f64, f64, u32)> = None;
                    let flush_deco = |page: &mut PageLayout, s: (f64, f64, u8, f64, [u8; 3])| {
                        let (x0, x1, deco, size, color) = s;
                        let th = (size * 0.06).max(0.35);
                        if deco & UNDERLINE != 0 {
                            page.rects.push(FillRect {
                                rect: Rect {
                                    x: x0,
                                    y: base + size * 0.12,
                                    w: x1 - x0,
                                    h: th,
                                },
                                color,
                            });
                        }
                        if deco & STRIKE != 0 {
                            page.rects.push(FillRect {
                                rect: Rect {
                                    x: x0,
                                    y: base - size * 0.28,
                                    w: x1 - x0,
                                    h: th,
                                },
                                color,
                            });
                        }
                    };
                    for f in &line.fragments {
                        let fx = x + dx + f.x;
                        let fw = book.get(f.font).to_pt(f.shaped.advance, f.size);
                        page.runs.push(GlyphRun {
                            x: fx,
                            y: base - f.rise,
                            font: f.font,
                            size: f.size,
                            shaped: f.shaped.clone(),
                            color: f.color,
                        });
                        let r = Rect {
                            x: fx,
                            y: base - f.size * 0.8,
                            w: fw,
                            h: f.size * 1.05,
                        };
                        area = Some(area.map_or(r, |a| a.union(r)));
                        // Decorations merge across neighbouring fragments.
                        match deco_span {
                            Some(s) if f.deco == s.2 && f.deco != 0 && fx - s.1 < f.size => {
                                deco_span = Some((s.0, fx + fw, s.2, s.3, s.4));
                            }
                            other => {
                                if let Some(s) = other {
                                    flush_deco(page, s);
                                }
                                deco_span =
                                    (f.deco != 0).then_some((fx, fx + fw, f.deco, f.size, f.color));
                            }
                        }
                        let is_link = f.tag & LINK_TAG != 0;
                        match link_span {
                            Some(s) if is_link && f.tag == s.2 => {
                                link_span = Some((s.0, fx + fw, s.2));
                            }
                            other => {
                                if let Some((x0, x1, tag)) = other {
                                    if let Some(uri) = links.get((tag & !LINK_TAG) as usize) {
                                        page.links.push(LinkArea {
                                            rect: Rect {
                                                x: x0,
                                                y: base - f.size * 0.8,
                                                w: x1 - x0,
                                                h: f.size * 1.05,
                                            },
                                            uri: uri.clone(),
                                        });
                                    }
                                }
                                link_span = is_link.then_some((fx, fx + fw, f.tag));
                            }
                        }
                    }
                    if let Some(s) = deco_span {
                        flush_deco(page, s);
                    }
                    if let Some((x0, x1, tag)) = link_span {
                        if let Some(uri) = links.get((tag & !LINK_TAG) as usize) {
                            let size = line.fragments.last().map_or(10.0, |f| f.size);
                            page.links.push(LinkArea {
                                rect: Rect {
                                    x: x0,
                                    y: base - size * 0.8,
                                    w: x1 - x0,
                                    h: size * 1.05,
                                },
                                uri: uri.clone(),
                            });
                        }
                    }
                }
                Piece::Image(i) => {
                    let r = i.rect.offset(x, top);
                    page.images.push(ImageBox {
                        rect: r,
                        asset: i.asset,
                        clip: i.clip.offset(x, top),
                    });
                    area = Some(area.map_or(r, |a| a.union(r)));
                }
                Piece::Fill(f) => {
                    let r = f.rect.offset(x, top);
                    page.rects.push(FillRect {
                        rect: r,
                        color: f.color,
                    });
                    area = Some(area.map_or(r, |a| a.union(r)));
                }
            }
        }
        // Empty lines draw nothing but still need a hit area (editing an empty paragraph).
        let col = page.frames[self.cur.col].rect;
        let area = area.or(Some(Rect {
            x: col.x,
            y: top,
            w: col.w,
            h: u.h,
        }));
        if let (Some(block), Some(mut r)) = (block, area) {
            // Hit areas span the full column width and the unit height.
            r = r.union(Rect {
                x: col.x,
                y: top,
                w: col.w,
                h: u.h,
            });
            match page.blocks.last_mut() {
                Some(last) if last.block == block && (r.y - last.rect.bottom()).abs() < 1.0 => {
                    last.rect = last.rect.union(r);
                }
                _ => page.blocks.push(BlockArea { block, rect: r }),
            }
        }
    }

    /// Place one planned block. Returns false when the page limit stopped the flow.
    fn place(&mut self, plan: &Plan, next: Option<&Plan>) -> bool {
        if plan.page_break {
            return self.new_page_start();
        }
        if plan.break_before && !self.new_page_start() {
            return false;
        }
        if plan.start_recto
            && self.fixed.is_none()
            && self.setup.facing_pages
            && self.cur.page % 2 == 1
        {
            // Leave the verso blank so the chapter opens on a right-hand page.
            let page = self.cur.page;
            loop {
                if !self.advance() {
                    return false;
                }
                if self.cur.page != page {
                    break;
                }
            }
        }
        if plan.sink > 0.0 && self.cur.fresh && self.cur.col == 0 {
            self.cur.used = self.cur.used.max(plan.sink);
        }
        let n = plan.units.len();
        let mut i = 0;
        let mut first = true;
        while i < n {
            let rect = self.rect();
            let sb = if first && !self.cur.fresh {
                plan.space_before
            } else {
                0.0
            };
            // How many units fit, and how many of those end at a legal break.
            let mut y = self.cur.used + sb;
            let mut queued = self.cur.foot.len();
            let mut foot = self.cur.foot_h;
            let mut fit = 0;
            let mut legal = 0;
            let mut ends: Vec<(f64, f64)> = Vec::new();
            let mut jump: Option<f64> = None;
            for j in i..n {
                let u = &plan.units[j];
                let nn = self.new_notes(&u.notes);
                let nh = self.note_height(&nn, queued);
                if y + u.h - u.slack + foot + nh > rect.h + 0.01 {
                    break;
                }
                if let Some(bottom) = self.obstacle_below(rect, rect.y + y, u.h - u.slack) {
                    jump = Some(bottom);
                    break;
                }
                y += u.h;
                foot += nh;
                queued += nn.len();
                fit += 1;
                ends.push((y, foot));
                if j + 1 == n || plan.breakable[j] {
                    legal = fit;
                }
            }
            let mut take = legal;
            // Keep-with-next: the whole block plus the start of the next one.
            if jump.is_none() && take == n - i && first && plan.keep_with_next && !self.cur.fresh {
                if let Some(nx) = next {
                    let (end_y, end_foot) = ends.last().copied().unwrap_or((y, foot));
                    let need = plan.space_after + nx.space_before + nx.first_chunk_height();
                    if end_y + need + end_foot > rect.h + 0.01 {
                        take = 0;
                    }
                }
            }
            if take == 0 && self.cur.fresh && jump.is_none() {
                // Nothing legal fits in an empty frame: break wherever it fits
                // (or place one unit) to guarantee progress.
                take = fit.max(1).min(n - i);
            }
            if take > 0 {
                let top0 = rect.y + self.cur.used + sb;
                let mut top = top0;
                for j in i..i + take {
                    let u = &plan.units[j];
                    if let (0, Some((level, title))) = (j, &plan.heading) {
                        self.outline.push(OutlineEntry {
                            level: *level,
                            title: title.clone(),
                            page: self.cur.page,
                            y: top,
                            block: plan.block,
                        });
                    }
                    self.emit(u, rect.x, top, Some(plan.block));
                    if self.log_lines {
                        self.line_log.push(LinePos {
                            block: plan.block,
                            line: j,
                            page: self.cur.page,
                            col: rect,
                            top,
                            h: u.h,
                        });
                    }
                    let nn = self.new_notes(&u.notes);
                    let nh = self.note_height(&nn, self.cur.foot.len());
                    self.cur.foot.extend(nn);
                    self.cur.foot_h += nh;
                    top += u.h;
                }
                if plan.is_text && i + take < n && n > 1 {
                    let left_after = n - i - take;
                    if take < 2 || left_after < 2 {
                        self.widows_orphans += 1;
                    }
                }
                let page = self.cur.page;
                self.pages[page].frames[self.cur.col].thread_index = self.cur.thread;
                self.last_filled = Some((page, self.cur.col));
                self.cur.used = top - rect.y;
                self.cur.fresh = false;
                i += take;
                first = false;
            }
            if let Some(bottom) = jump {
                // Continue below the obstacle in the same column, if room remains.
                if i < n && bottom < rect.bottom() - 1.0 {
                    self.cur.used = self.cur.used.max(bottom - rect.y);
                    continue;
                }
            }
            if i < n {
                if !self.advance() {
                    return false;
                }
                // Repeat table header rows at the top of the continuation.
                if i > 0 && !plan.repeat.is_empty() {
                    let rect = self.rect();
                    let mut top = rect.y;
                    for u in &plan.repeat {
                        self.emit(u, rect.x, top, Some(plan.block));
                        top += u.h;
                    }
                    self.cur.used = top - rect.y;
                    self.cur.fresh = false;
                }
            }
        }
        if !self.cur.fresh {
            self.cur.used += plan.space_after;
        }
        true
    }
}

/// Lay out the first story of `doc` with autoflow.
pub fn layout(
    doc: &Document,
    book: &FontBook,
    fonts: &Fonts,
    cache: &mut LayoutCache,
    opts: &FlowOptions,
) -> LayoutResult {
    let Some(toc) = doc.toc.clone().filter(|t| doc.block(t.heading).is_some()) else {
        return layout_pass(doc, book, fonts, cache, opts);
    };
    // Two passes: placeholder numbers first, then the real page labels.
    let entries = toc_entries(doc, &toc);
    let first = with_toc(doc, &toc, &entries, &HashMap::new());
    let r = layout_pass(&first, book, fonts, cache, opts);
    let labels: HashMap<BlockId, String> = entries
        .iter()
        .filter_map(|(id, _, _)| {
            let (p, _) = r.find_block(*id)?;
            let l = &r.pages[p].label;
            Some((
                *id,
                if l.is_empty() {
                    (p + 1).to_string()
                } else {
                    l.clone()
                },
            ))
        })
        .collect();
    let second = with_toc(doc, &toc, &entries, &labels);
    layout_pass(&second, book, fonts, cache, opts)
}

/// Headings listed in the contents: (block, level, text).
fn toc_entries(doc: &Document, toc: &pm_model::doc::Toc) -> Vec<(BlockId, u8, String)> {
    let Some(story) = doc.stories.first() else {
        return Vec::new();
    };
    let after = story
        .blocks
        .iter()
        .position(|b| b.id == toc.heading)
        .unwrap_or(0);
    let top = story
        .blocks
        .iter()
        .filter_map(|b| match b.role {
            Role::Heading(l) if !b.hidden => Some(l),
            _ => None,
        })
        .min()
        .unwrap_or(1);
    story
        .blocks
        .iter()
        .enumerate()
        .filter_map(|(i, b)| match b.role {
            Role::Heading(l)
                if !b.hidden
                    && b.id != toc.heading
                    && i > after
                    && l >= top
                    && l < top + toc.depth.max(1) =>
            {
                let t = b.text().trim().to_string();
                (!t.is_empty()).then_some((b.id, l - top + 1, t))
            }
            _ => None,
        })
        .collect()
}

/// A copy of `doc` with the contents entries placed after the TOC heading.
fn with_toc(
    doc: &Document,
    toc: &pm_model::doc::Toc,
    entries: &[(BlockId, u8, String)],
    labels: &HashMap<BlockId, String>,
) -> Document {
    use pm_model::doc::{NamedStyle, TabAlign, TabLeader, TabStop};
    let mut d = doc.clone();
    let col = columns_for_page(&d.setup, 0)[0];
    for lvl in 1..=3u8 {
        let name = format!("TOC {lvl}");
        if d.styles.named(&name).is_some() {
            continue;
        }
        let mut st = d.styles.body.clone();
        st.first_line_indent = Pt::ZERO;
        st.align = DocAlign::Left;
        st.hyphenate = false;
        st.left_indent = Pt(st.font_size.0 * 1.5 * (lvl as f64 - 1.0));
        st.right_indent = Pt::ZERO;
        st.space_before = Pt(if lvl == 1 { st.leading.0 * 0.35 } else { 0.0 });
        st.space_after = Pt::ZERO;
        st.tabs = vec![TabStop {
            position: Pt(col.w),
            align: TabAlign::Right,
            leader: TabLeader::Dots,
            decimal: None,
        }];
        d.styles.custom.push(NamedStyle {
            name,
            based_on: None,
            next: None,
            style: st,
        });
    }
    let Some(story) = d.stories.first_mut() else {
        return d;
    };
    let Some(at) = story.blocks.iter().position(|b| b.id == toc.heading) else {
        return d;
    };
    let new: Vec<Block> = entries
        .iter()
        .map(|(id, lvl, text)| {
            let page = labels.get(id).cloned().unwrap_or_else(|| "000".into());
            let mut b = Block::new(
                BlockId(0),
                Role::Paragraph,
                vec![Run::plain(format!("{text}\t{page}"))],
            );
            b.style = Some(format!("TOC {}", (*lvl).min(3)));
            b
        })
        .collect();
    story.blocks.splice(at + 1..at + 1, new);
    d
}

/// Lay out, then let text run beside wrap-around items (LAY-20): lines that
/// meet such an item are recomposed shorter on its wider side, and the flow is
/// repeated until the positions settle (at most five passes).
fn layout_pass(
    doc: &Document,
    book: &FontBook,
    fonts: &Fonts,
    cache: &mut LayoutCache,
    opts: &FlowOptions,
) -> LayoutResult {
    let around = around_obstacles(doc);
    let mut wraps = HashMap::new();
    let mut r = layout_once(doc, book, fonts, cache, opts, wraps.clone());
    if around.is_empty() {
        return r;
    }
    for _ in 0..4 {
        let next = wrap_lines(&r, &around);
        if next == wraps {
            break;
        }
        wraps = next;
        r = layout_once(doc, book, fonts, cache, opts, wraps.clone());
    }
    r
}

/// Wrap-around items: page and area (standoff included).
fn around_obstacles(doc: &Document) -> Vec<(usize, Rect)> {
    let (w, h) = (doc.setup.size.width.0, doc.setup.size.height.0);
    doc.items
        .iter()
        .filter(|i| i.wraps_around())
        .map(|i| {
            let [x, y, rw, rh] = i.rect_on(w, h);
            let s = i.standoff.max(0.0);
            (
                i.page,
                Rect {
                    x: x - s,
                    y: y - s,
                    w: rw + 2.0 * s,
                    h: rh + 2.0 * s,
                },
            )
        })
        .collect()
}

/// Narrowest useful measure beside an item; below it the text jumps instead.
const MIN_WRAP_MEASURE: f64 = 48.0;

/// Which lines of which blocks meet a wrap-around item, and how much to
/// shorten and shift them.
fn wrap_lines(r: &LayoutResult, around: &[(usize, Rect)]) -> HashMap<BlockId, WrapLines> {
    let mut out: HashMap<BlockId, WrapLines> = HashMap::new();
    for l in &r.lines {
        for (page, o) in around {
            if *page != l.page
                || o.y >= l.top + l.h
                || o.bottom() <= l.top
                || o.x >= l.col.right()
                || o.right() <= l.col.x
            {
                continue;
            }
            let left = o.x - l.col.x;
            let right = l.col.right() - o.right();
            let (cut, dx) = if right >= left {
                (
                    (o.right() - l.col.x).max(0.0),
                    (o.right() - l.col.x).max(0.0),
                )
            } else {
                ((l.col.right() - o.x).max(0.0), 0.0)
            };
            if l.col.w - cut < MIN_WRAP_MEASURE {
                continue;
            }
            let e = out.entry(l.block).or_insert(WrapLines {
                from: l.line,
                count: 0,
                cut,
                dx,
            });
            let end = (e.from + e.count).max(l.line + 1);
            e.from = e.from.min(l.line);
            e.count = end - e.from;
            e.cut = e.cut.max(cut);
            e.dx = e.dx.max(dx);
        }
    }
    out
}

fn layout_once(
    doc: &Document,
    book: &FontBook,
    fonts: &Fonts,
    cache: &mut LayoutCache,
    opts: &FlowOptions,
    wraps: HashMap<BlockId, WrapLines>,
) -> LayoutResult {
    let setup = &doc.setup;
    let col0 = columns_for_page(setup, 0)[0];
    cache.missing.clear();

    // Note numbering in reading order, footnotes and endnotes counted separately.
    let mut note_tags = HashMap::new();
    let mut tag_notes = Vec::new();
    let mut counts = [0usize; 2];
    for b in doc.stories.iter().flat_map(|s| s.blocks.iter()) {
        let mut visit = |runs: &[Run]| {
            for r in runs {
                if let Some(id) = r.note {
                    if note_tags.contains_key(&id) {
                        continue;
                    }
                    if let Some(note) = doc.note(id) {
                        let k = (note.kind == NoteKind::Endnote) as usize;
                        counts[k] += 1;
                        tag_notes.push(id);
                        note_tags.insert(id, (tag_notes.len() as u32, counts[k]));
                    }
                }
            }
        };
        visit(&b.runs);
        if let Some(t) = &b.table {
            for c in t.rows.iter().flat_map(|r| r.cells.iter()) {
                for cb in &c.blocks {
                    visit(&cb.runs);
                }
            }
        }
    }

    let ctx = Ctx {
        doc,
        book,
        fonts,
        note_tags,
        tag_notes,
        width: col0.w,
        col_height: col0.h,
        wraps,
        cur_block: std::cell::Cell::new(None),
    };

    // Footnote bodies, composed at the column width.
    let fstyle = &doc.styles.footnote;
    let mut note_plans = HashMap::new();
    let mut endnotes: Vec<(usize, NoteId)> = Vec::new();
    for note in &doc.notes {
        let Some(&(_, number)) = ctx.note_tags.get(&note.id) else {
            continue;
        };
        if note.kind == NoteKind::Endnote {
            endnotes.push((number, note.id));
            continue;
        }
        let mut units = Vec::new();
        for (k, b) in note.blocks.iter().enumerate() {
            let mut runs = b.runs.clone();
            if k == 0 {
                runs.insert(0, Run::plain(format!("{number}\u{2002}")));
            }
            units
                .extend(ctx.text_units(cache, &runs, fstyle, 0.0, 0.0, None, ctx.width, 0.0, None));
        }
        if units.is_empty() {
            units = ctx.text_units(
                cache,
                &[Run::plain(format!("{number}"))],
                fstyle,
                0.0,
                0.0,
                None,
                ctx.width,
                0.0,
                None,
            );
        }
        note_plans.insert(note.id, units);
    }

    let mut placer = Placer {
        ctx: &ctx,
        setup,
        pages: Vec::new(),
        cur: Cursor {
            page: 0,
            col: 0,
            used: 0.0,
            fresh: true,
            thread: 0,
            foot: Vec::new(),
            foot_h: 0.0,
        },
        note_plans,
        note_gap: fstyle.leading.0 * 0.25,
        sep_h: fstyle.leading.0 * 1.1,
        outline: Vec::new(),
        last_filled: None,
        max_pages: opts.max_pages.max(1),
        overset: false,
        widows_orphans: 0,
        fixed: None,
        fixed_pos: 0,
        story_overset: Vec::new(),
        obstacles: obstacles(doc),
        line_log: Vec::new(),
        log_lines: true,
    };
    placer.new_page();

    let Some(story) = doc.stories.first() else {
        return finish(placer, doc, book, fonts, opts, 0);
    };

    let mut plans = plan_blocks(&ctx, cache, &story.blocks);
    // Endnotes gather at the end of the story under a "Notes" heading.
    if !endnotes.is_empty() {
        endnotes.sort();
        let mut extra = vec![Block::new(
            BlockId(0),
            Role::Heading(2),
            vec![Run::plain("Notes")],
        )];
        for (number, id) in &endnotes {
            if let Some(note) = doc.note(*id) {
                for (k, b) in note.blocks.iter().enumerate() {
                    let mut nb = b.clone();
                    nb.role = Role::Paragraph;
                    nb.style = None;
                    if k == 0 {
                        nb.runs.insert(0, Run::plain(format!("{number}.\u{2002}")));
                    }
                    extra.push(nb);
                }
            }
        }
        let mut more = plan_blocks(&ctx, cache, &extra);
        for p in more.iter_mut().skip(1) {
            p.space_before = fstyle.leading.0 * 0.3;
        }
        plans.extend(more);
    }

    let mut overset_lines = 0;
    for k in 0..plans.len() {
        if !placer.place(&plans[k], plans.get(k + 1)) {
            overset_lines = plans[k..]
                .iter()
                .map(|p| p.units.len())
                .sum::<usize>()
                .max(1);
            break;
        }
    }
    placer.flush_footnotes();
    place_items(&mut placer, doc, cache, opts);
    finish(placer, doc, book, fonts, opts, overset_lines)
}

/// Wrap obstacles from page items, at the current page size.
fn obstacles(doc: &Document) -> Vec<(usize, Rect, ItemId)> {
    let (w, h) = (doc.setup.size.width.0, doc.setup.size.height.0);
    doc.items
        .iter()
        .filter(|i| i.wraps() && !i.wraps_around())
        .map(|i| {
            let [x, y, rw, rh] = i.rect_on(w, h);
            let s = i.standoff.max(0.0);
            (
                i.page,
                Rect {
                    x: x - s,
                    y: y - s,
                    w: rw + 2.0 * s,
                    h: rh + 2.0 * s,
                },
                i.id,
            )
        })
        .collect()
}

/// Pages needed for page items, frames from items, item shapes and images, and
/// extra stories flowed through their threaded text frames (LAY-03, LAY-32).
fn place_items(placer: &mut Placer, doc: &Document, cache: &mut LayoutCache, opts: &FlowOptions) {
    if doc.items.is_empty() {
        return;
    }
    if let Some(m) = doc.items.iter().map(|i| i.page).max() {
        while placer.pages.len() <= m && placer.pages.len() < opts.max_pages {
            placer.new_page();
        }
    }
    let n = placer.pages.len();
    // Shapes, images and text-frame registration.
    let mut threads: HashMap<StoryId, Vec<(u32, u64, usize, usize)>> = HashMap::new();
    for item in &doc.items {
        if item.page >= n {
            continue;
        }
        let page = &mut placer.pages[item.page];
        let [x, y, w, h] = item.rect_on(page.width, page.height);
        let r = Rect {
            x,
            y,
            w: w.max(0.0),
            h: h.max(0.0),
        };
        let p = item.paint;
        let stroke = p
            .stroke
            .filter(|_| p.stroke_width > 0.0)
            .map(|c| (c, p.stroke_width));
        let shape = |kind| ShapeBox {
            kind,
            rect: r,
            fill: p.fill,
            stroke,
        };
        match &item.kind {
            ItemKind::Rect { radius } => {
                page.shapes.push(shape(ShapeKind::Rect { radius: *radius }))
            }
            ItemKind::Ellipse => page.shapes.push(shape(ShapeKind::Ellipse)),
            ItemKind::Line { rising } => page.shapes.push(ShapeBox {
                fill: None,
                ..shape(ShapeKind::Line { rising: *rising })
            }),
            ItemKind::Image {
                asset,
                fit,
                offset,
                scale,
            } => {
                if p.fill.is_some() {
                    page.shapes.push(ShapeBox {
                        stroke: None,
                        ..shape(ShapeKind::Rect { radius: 0.0 })
                    });
                }
                if let Some(a) = doc.asset(*asset) {
                    let (iw, ih) = (a.width_px.max(1) as f64, a.height_px.max(1) as f64);
                    let base = match fit {
                        Fit::Fit => (r.w / iw).min(r.h / ih),
                        Fit::Fill => (r.w / iw).max(r.h / ih),
                        Fit::Center => 1.0,
                    };
                    let k = base * scale.max(0.01);
                    let (dw, dh) = (iw * k, ih * k);
                    page.images.push(ImageBox {
                        rect: Rect {
                            x: r.x + (r.w - dw) / 2.0 + offset[0],
                            y: r.y + (r.h - dh) / 2.0 + offset[1],
                            w: dw,
                            h: dh,
                        },
                        asset: *asset,
                        clip: r,
                    });
                }
                if stroke.is_some() {
                    page.shapes.push(ShapeBox {
                        fill: None,
                        ..shape(ShapeKind::Rect { radius: 0.0 })
                    });
                }
            }
            ItemKind::Text {
                story,
                order,
                columns,
                gutter,
                inset,
            } => {
                if p.fill.is_some() || stroke.is_some() {
                    page.shapes.push(shape(ShapeKind::Rect { radius: 0.0 }));
                }
                let inner = Rect {
                    x: r.x + inset,
                    y: r.y + inset,
                    w: (r.w - 2.0 * inset).max(1.0),
                    h: (r.h - 2.0 * inset).max(1.0),
                };
                let cols = (*columns).max(1) as f64;
                let cw = ((inner.w - gutter * (cols - 1.0)) / cols).max(1.0);
                for c in 0..(*columns).max(1) {
                    page.frames.push(TextFrame {
                        rect: Rect {
                            x: inner.x + c as f64 * (cw + gutter),
                            y: inner.y,
                            w: cw,
                            h: inner.h,
                        },
                        thread_index: 0,
                        overset: false,
                        is_last: false,
                        story: Some(*story),
                        item: Some(item.id),
                    });
                    let fi = page.frames.len() - 1;
                    threads.entry(*story).or_default().push((
                        *order,
                        item.id.0 * 64 + c as u64,
                        item.page,
                        fi,
                    ));
                }
            }
        }
    }
    // Flow each extra story through its frames.
    for story in doc.stories.iter().skip(1) {
        let Some(mut frames) = threads.remove(&story.id) else {
            continue;
        };
        frames.sort();
        let list: Vec<(usize, usize)> = frames.iter().map(|f| (f.2, f.3)).collect();
        let (first_page, first_col) = list[0];
        let width = list
            .iter()
            .map(|(p, c)| placer.pages[*p].frames[*c].rect.w)
            .fold(f64::INFINITY, f64::min);
        let height = list
            .iter()
            .map(|(p, c)| placer.pages[*p].frames[*c].rect.h)
            .fold(0.0, f64::max);
        let ctx = Ctx {
            doc,
            book: placer.ctx.book,
            fonts: placer.ctx.fonts,
            note_tags: placer.ctx.note_tags.clone(),
            tag_notes: placer.ctx.tag_notes.clone(),
            width,
            col_height: height,
            wraps: HashMap::new(),
            cur_block: std::cell::Cell::new(None),
        };
        let plans = plan_blocks(&ctx, cache, &story.blocks);
        let mut sub = Placer {
            ctx: &ctx,
            setup: placer.setup,
            pages: std::mem::take(&mut placer.pages),
            cur: Cursor {
                page: first_page,
                col: first_col,
                used: 0.0,
                fresh: true,
                thread: 0,
                foot: Vec::new(),
                foot_h: 0.0,
            },
            note_plans: placer.note_plans.clone(),
            note_gap: placer.note_gap,
            sep_h: placer.sep_h,
            outline: Vec::new(),
            last_filled: None,
            max_pages: placer.max_pages,
            overset: false,
            widows_orphans: 0,
            fixed: Some(list.clone()),
            fixed_pos: 0,
            story_overset: Vec::new(),
            obstacles: placer.obstacles.clone(),
            line_log: Vec::new(),
            log_lines: false,
        };
        let mut over = 0;
        for k in 0..plans.len() {
            if !sub.place(&plans[k], plans.get(k + 1)) {
                over = plans[k..]
                    .iter()
                    .map(|p| p.units.len())
                    .sum::<usize>()
                    .max(1);
                break;
            }
        }
        sub.flush_footnotes();
        for (i, (p, c)) in list.iter().enumerate() {
            let f = &mut sub.pages[*p].frames[*c];
            f.thread_index = i;
            f.is_last = i + 1 == list.len();
            f.overset = over > 0 && i + 1 == list.len();
        }
        placer.pages = sub.pages;
        placer.widows_orphans += sub.widows_orphans;
        if over > 0 {
            placer.story_overset.push((story.id, over));
        }
    }
}

fn finish(
    mut placer: Placer,
    doc: &Document,
    book: &FontBook,
    fonts: &Fonts,
    opts: &FlowOptions,
    overset_lines: usize,
) -> LayoutResult {
    let setup = &doc.setup;
    if placer.overset {
        let p = placer.cur.page;
        if let Some(f) = placer.pages[p].frames.last_mut() {
            f.overset = true;
        }
    }
    // Remove empty trailing pages created by a final column advance (but keep
    // pages that hold page items).
    let min_pages = doc.items.iter().map(|i| i.page + 1).max().unwrap_or(1);
    while placer.pages.len() > min_pages.max(1)
        && placer
            .pages
            .last()
            .is_some_and(|p| p.runs.is_empty() && p.images.is_empty() && p.rects.is_empty())
    {
        placer.pages.pop();
    }
    if let Some((p, c)) = placer.last_filled {
        if let Some(f) = placer.pages.get_mut(p).and_then(|pg| pg.frames.get_mut(c)) {
            f.is_last = true;
        }
    }
    let mut pages = placer.pages;
    let outline = placer.outline;
    if opts.folios {
        add_folios(&mut pages, setup, book, fonts, doc);
    }
    if opts.running_heads {
        add_running_heads(&mut pages, setup, book, fonts, doc, &outline);
    }
    LayoutResult {
        pages,
        overset_lines,
        outline,
        widows_orphans: placer.widows_orphans,
        story_overset: placer.story_overset,
        lines: placer.line_log,
    }
}

/// Page numbers centred in the bottom margin (master-page item, STY-04).
fn add_folios(
    pages: &mut [PageLayout],
    setup: &PageSetup,
    book: &FontBook,
    fonts: &Fonts,
    doc: &Document,
) {
    use pm_model::doc::Numbering;
    let size = 9.0;
    let font = fonts.serif.regular;
    // Section of each page: the section of the first block on it, else the
    // previous page's (MAN-02). Sections are ordered by their start block.
    let order: HashMap<BlockId, usize> = doc
        .stories
        .first()
        .map(|s| {
            s.blocks
                .iter()
                .enumerate()
                .map(|(i, b)| (b.id, i))
                .collect()
        })
        .unwrap_or_default();
    let mut sections: Vec<(usize, &pm_model::doc::Section)> = doc
        .sections
        .iter()
        .filter_map(|s| order.get(&s.start).map(|&i| (i, s)))
        .collect();
    sections.sort_by_key(|(i, _)| *i);
    let mut current: Option<usize> = None;
    let mut number = 0usize;
    for p in pages.iter_mut() {
        let first = p.blocks.first().and_then(|b| order.get(&b.block)).copied();
        if let Some(fi) = first {
            let k = sections.iter().rposition(|(i, _)| *i <= fi);
            if k != current {
                if let Some(k) = k {
                    if sections[k].1.restart {
                        number = 0;
                    }
                }
                current = k;
            }
        }
        number += 1;
        let label_style = current
            .map(|k| sections[k].1.numbering)
            .unwrap_or(Numbering::Arabic);
        p.label = match label_style {
            Numbering::Arabic => number.to_string(),
            Numbering::Roman => roman(number as u32),
            Numbering::None => String::new(),
        };
        // Pages before the first section, and display pages (title,
        // dedication, epigraph, part titles), are counted but not numbered.
        if current.is_none() && !sections.is_empty() {
            continue;
        }
        let display = !p.blocks.is_empty()
            && p.blocks.iter().all(|pb| {
                order.get(&pb.block) == Some(&0)
                    || doc.block(pb.block).is_some_and(|b| {
                        b.role.is_heading()
                            || matches!(b.style.as_deref(), Some("Dedication" | "Epigraph"))
                    })
            });
        if display && !sections.is_empty() {
            continue;
        }
        let style = current
            .map(|k| sections[k].1.numbering)
            .unwrap_or(Numbering::Arabic);
        let text = match style {
            Numbering::Arabic => number.to_string(),
            Numbering::Roman => roman(number as u32),
            Numbering::None => continue,
        };
        // Blank pages (left empty before a recto chapter) carry no folio.
        if p.runs.is_empty() && p.images.is_empty() && p.shapes.is_empty() {
            continue;
        }
        let shaped = book.shape(font, &text);
        let w = book.get(font).to_pt(shaped.advance, size);
        let bottom_margin = setup.page_margins(p.index).bottom.0;
        let y = p.height - bottom_margin / 2.0 + size * 0.35;
        p.folio.push(GlyphRun {
            x: (p.width - w) / 2.0,
            y,
            font,
            size,
            shaped,
            color: [0x1a, 0x1a, 0x1a],
        });
    }
}

/// Running heads (STY-04): the book title on left pages, the current chapter on
/// right pages; none on the first page or where a chapter starts.
fn add_running_heads(
    pages: &mut [PageLayout],
    setup: &PageSetup,
    book: &FontBook,
    fonts: &Fonts,
    doc: &Document,
    outline: &[OutlineEntry],
) {
    // Chapters are H1s, unless the only H1 is the title, then H2s.
    let h1 = outline.iter().filter(|o| o.level == 1).count();
    let chapter_level = if h1 >= 2 { 1 } else { 2 };
    let chapters: Vec<&OutlineEntry> = outline
        .iter()
        .filter(|o| o.level == chapter_level)
        .collect();
    let title = if !doc.meta.title.trim().is_empty() {
        doc.meta.title.clone()
    } else {
        outline
            .iter()
            .find(|o| o.level == 1)
            .map(|o| o.title.clone())
            .unwrap_or_default()
    };
    if chapters.is_empty() && title.is_empty() {
        return;
    }
    let size = 7.5;
    let font = fonts.sans.regular;
    for p in pages.iter_mut() {
        if p.index == 0 || p.runs.is_empty() {
            continue;
        }
        if chapters.iter().any(|c| c.page == p.index)
            || outline.iter().any(|o| o.page == p.index && o.level == 1)
        {
            continue;
        }
        let left_page = setup.facing_pages && p.index % 2 == 1;
        let current = chapters
            .iter()
            .rev()
            .find(|c| c.page < p.index)
            .map(|c| c.title.clone());
        let text = if left_page || !setup.facing_pages && current.is_none() {
            title.clone()
        } else {
            current.unwrap_or_else(|| title.clone())
        };
        let text = text.trim().to_uppercase();
        if text.is_empty() {
            continue;
        }
        let shaped = book.shape(font, &text);
        let w = book.get(font).to_pt(shaped.advance, size);
        let m = setup.page_margins(p.index);
        let x = if !setup.facing_pages {
            (p.width - w) / 2.0
        } else if left_page {
            m.left.0
        } else {
            p.width - m.right.0 - w
        };
        let y = m.top.0 * 0.55 + size * 0.35;
        p.folio.push(GlyphRun {
            x,
            y,
            font,
            size,
            shaped,
            color: FURNITURE,
        });
    }
}

/// Convenience: points from millimetres, for callers building setups.
pub fn mm(v: f64) -> Pt {
    Pt::from_mm(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_model::doc::StyleSheet;
    use pm_model::doc::{Block, Figure, NoteKind, Run, Table, TableCell, TableRow};
    use pm_model::page::{find_preset, Insets, PageSetup};
    use pm_text::font::load_bundled;

    pub(crate) fn sample_text(chapters: usize) -> String {
        let mut s = String::new();
        for c in 1..=chapters {
            s.push_str(&format!("# Chapter {c}\n\n"));
            for p in 0..12 {
                s.push_str(&format!(
                    "Paragraph {p} of chapter {c}. A page layout program places text and \
                     pictures on pages the way a paste-up artist once did on a drafting table. \
                     Text flows from frame to frame, and when the page size changes, every \
                     paragraph is composed again so that the spacing stays even and the lines \
                     remain comfortable to read. Hyphenation and justification work together \
                     to avoid rivers of white space running down the column.\n\n"
                ));
                if p == 5 {
                    s.push_str(
                        "## A section heading\n\n- First point in a list\n- Second point, \
                        which is a little longer so that it wraps onto another line in a narrow \
                        column\n1. Numbered step one\n2. Numbered step two\n\n",
                    );
                }
            }
        }
        s
    }

    fn setup(name: &str) -> PageSetup {
        let mut s = PageSetup::for_preset(&find_preset(name).unwrap());
        s.margins = Insets::uniform(mm(15.0));
        s
    }

    fn run(doc: &Document) -> (LayoutResult, FontBook, LayoutCache) {
        let mut book = FontBook::default();
        let fonts = load_bundled(&mut book).unwrap();
        let mut cache = LayoutCache::default();
        let r = layout(doc, &book, &fonts, &mut cache, &FlowOptions::default());
        (r, book, cache)
    }

    fn text_of(r: &LayoutResult) -> String {
        r.pages
            .iter()
            .flat_map(|p| p.runs.iter())
            .map(|g| g.shaped.text.as_str())
            .collect::<Vec<_>>()
            .join("")
    }

    fn squash(s: &str) -> String {
        s.chars()
            .filter(|c| !c.is_whitespace() && *c != '-' && *c != '#')
            .collect()
    }

    #[test]
    fn story_flows_across_pages_without_loss() {
        let src = sample_text(3);
        let doc = Document::from_simple_markdown(setup("A5"), StyleSheet::book(Pt(10.0)), &src);
        let (r, _, _) = run(&doc);
        assert!(r.pages.len() > 3, "pages {}", r.pages.len());
        assert_eq!(r.overset_lines, 0);
        // Every word appears, in order (markers like "•" and "1." are extra).
        let out = squash(&text_of(&r))
            .replace('•', "")
            .replace("1.", "")
            .replace("2.", "");
        let mut expected = String::new();
        for b in &doc.stories[0].blocks {
            expected.push_str(&b.text());
        }
        assert_eq!(out, squash(&expected).replace("1.", "").replace("2.", ""));
    }

    #[test]
    fn text_stays_inside_columns() {
        let src = sample_text(2);
        let mut s = setup("A4");
        s.columns = 2;
        let doc = Document::from_simple_markdown(s, StyleSheet::book(Pt(9.0)), &src);
        let (r, book, _) = run(&doc);
        for p in &r.pages {
            for g in &p.runs {
                let right = g.x + book.get(g.font).to_pt(g.shaped.advance, g.size);
                let inside = p.frames.iter().any(|f| {
                    g.x >= f.rect.x - 0.01
                        && right <= f.rect.x + f.rect.w + 0.01
                        && g.y <= f.rect.bottom() + 0.01
                });
                assert!(
                    inside,
                    "run {:?} at ({}, {}) outside frames on page {}",
                    g.shaped.text, g.x, g.y, p.index
                );
            }
        }
    }

    #[test]
    fn headings_are_never_stranded_at_column_bottom() {
        let src = sample_text(6);
        let doc =
            Document::from_simple_markdown(setup("4 × 4 in"), StyleSheet::book(Pt(9.0)), &src);
        let (r, book, _) = run(&doc);
        let bold = load_bundled(&mut FontBook::default()).unwrap().serif.bold;
        let _ = book;
        for p in &r.pages {
            for f in &p.frames {
                let in_frame: Vec<&GlyphRun> = p
                    .runs
                    .iter()
                    .filter(|g| g.x >= f.rect.x && g.x < f.rect.x + f.rect.w)
                    .collect();
                if let Some(last_y) = in_frame.iter().map(|g| g.y).reduce(f64::max) {
                    let last_line_bold = in_frame
                        .iter()
                        .filter(|g| g.y == last_y)
                        .all(|g| g.font == bold);
                    assert!(
                        !last_line_bold,
                        "heading stranded at bottom of page {}",
                        p.index
                    );
                }
            }
        }
    }

    #[test]
    fn changing_page_size_reflows_and_reuses_cache() {
        let src = sample_text(4);
        let mut doc = Document::from_simple_markdown(setup("A4"), StyleSheet::book(Pt(10.0)), &src);
        let mut book = FontBook::default();
        let fonts = load_bundled(&mut book).unwrap();
        let mut cache = LayoutCache::default();
        let a4 = layout(&doc, &book, &fonts, &mut cache, &FlowOptions::default());
        doc.setup = setup("4 × 4 in");
        let a6 = layout(&doc, &book, &fonts, &mut cache, &FlowOptions::default());
        assert!(a6.pages.len() > a4.pages.len() * 2);
        // Back to A4: everything comes from the cache.
        doc.setup = setup("A4");
        let before = cache.misses;
        let again = layout(&doc, &book, &fonts, &mut cache, &FlowOptions::default());
        assert_eq!(cache.misses, before);
        assert_eq!(again, a4);
    }

    #[test]
    fn page_limit_reports_overset() {
        let src = sample_text(3);
        let doc =
            Document::from_simple_markdown(setup("4 × 4 in"), StyleSheet::book(Pt(10.0)), &src);
        let mut book = FontBook::default();
        let fonts = load_bundled(&mut book).unwrap();
        let mut cache = LayoutCache::default();
        let r = layout(
            &doc,
            &book,
            &fonts,
            &mut cache,
            &FlowOptions {
                max_pages: 2,
                folios: false,
                running_heads: false,
            },
        );
        assert_eq!(r.pages.len(), 2);
        assert!(r.overset_lines > 0);
        assert!(r.pages[1].frames.last().unwrap().overset);
    }

    #[test]
    fn every_page_has_a_folio() {
        let doc = Document::from_simple_markdown(
            setup("A5"),
            StyleSheet::book(Pt(10.0)),
            &sample_text(2),
        );
        let (r, _, _) = run(&doc);
        for (i, p) in r.pages.iter().enumerate() {
            assert_eq!(p.folio[0].shaped.text, (i + 1).to_string());
        }
    }

    #[test]
    fn empty_document_has_one_page() {
        let doc = Document::new(setup("A4"), StyleSheet::book(Pt(10.0)));
        let (r, _, _) = run(&doc);
        assert_eq!(r.pages.len(), 1);
    }

    fn para(d: &mut Document, s: pm_model::doc::StoryId, t: &str) {
        d.push_block(s, Role::Paragraph, vec![Run::plain(t)]);
    }

    const LONG: &str = "Text flows from frame to frame, and when the page size changes, every \
        paragraph is composed again so that the spacing stays even and the lines remain \
        comfortable to read.";

    #[test]
    fn footnotes_sit_at_the_foot_of_the_page_they_are_referenced_on() {
        let mut d = Document::new(setup("A5"), StyleSheet::book(Pt(10.0)));
        let s = d.add_story();
        let mut ids = Vec::new();
        for i in 0..40 {
            let n = d.add_note(
                NoteKind::Footnote,
                vec![Block::new(
                    BlockId(0),
                    Role::Paragraph,
                    vec![Run::plain(format!("Note body {i}."))],
                )],
            );
            ids.push(n);
            d.push_block(s, Role::Paragraph, vec![Run::plain(LONG), Run::note_ref(n)]);
        }
        d.assign_ids();
        let (r, _, _) = run(&d);
        assert_eq!(r.overset_lines, 0);
        for p in &r.pages {
            let body_bottom = p
                .runs
                .iter()
                .filter(|g| g.size > 8.5)
                .map(|g| g.y)
                .fold(0.0, f64::max);
            let notes: Vec<&GlyphRun> = p.runs.iter().filter(|g| g.shaped.text == "Note").collect();
            for n in &notes {
                assert!(
                    n.y > body_bottom,
                    "note above body text on page {}",
                    p.index
                );
                assert!(n.y <= p.margins.bottom() + 0.01, "note below margin");
            }
            // Every reference mark on the page has its note on the same page.
            let refs = p
                .runs
                .iter()
                .filter(|g| g.size < 7.0 && g.shaped.text.chars().all(|c| c.is_ascii_digit()))
                .count();
            assert_eq!(refs, notes.len(), "page {}", p.index);
        }
        let total: usize = r
            .pages
            .iter()
            .map(|p| p.runs.iter().filter(|g| g.shaped.text == "Note").count())
            .sum();
        assert_eq!(total, 40);
    }

    #[test]
    fn tables_break_between_rows_and_repeat_the_header() {
        let mut d = Document::new(setup("4 × 4 in"), StyleSheet::book(Pt(10.0)));
        let s = d.add_story();
        let mut rows = vec![TableRow {
            cells: vec![
                TableCell::text("Size"),
                TableCell::text("Width"),
                TableCell::text("Height"),
            ],
            header: true,
        }];
        for i in 0..60 {
            rows.push(TableRow {
                cells: vec![
                    TableCell::text(format!("Row{i}")),
                    TableCell::text("148 mm"),
                    TableCell::text("210 mm"),
                ],
                header: false,
            });
        }
        let mut b = Block::new(BlockId(0), Role::Table, vec![]);
        b.table = Some(Box::new(Table {
            rows,
            col_widths: vec![],
        }));
        d.push(s, b);
        d.assign_ids();
        let (r, book, _) = run(&d);
        assert!(r.pages.len() >= 2);
        for p in &r.pages {
            let headers = p.runs.iter().filter(|g| g.shaped.text == "Size").count();
            assert_eq!(headers, 1, "header row on page {}", p.index);
            for g in &p.runs {
                let right = g.x + book.get(g.font).to_pt(g.shaped.advance, g.size);
                assert!(right <= p.margins.right() + 0.5);
            }
        }
        let all: usize = r
            .pages
            .iter()
            .map(|p| {
                p.runs
                    .iter()
                    .filter(|g| g.shaped.text.starts_with("Row"))
                    .count()
            })
            .sum();
        assert_eq!(all, 60);
    }

    #[test]
    fn figures_scale_to_the_column_and_keep_their_caption() {
        let mut d = Document::new(setup("A5"), StyleSheet::book(Pt(10.0)));
        let s = d.add_story();
        para(&mut d, s, LONG);
        let a = d.add_asset("p.png", "image/png", vec![], 4000, 3000);
        let mut b = Block::new(
            BlockId(0),
            Role::Figure,
            vec![Run::plain("Figure 1. A caption.")],
        );
        b.figure = Some(Figure {
            asset: a,
            alt: "x".into(),
            width: 1.0,
        });
        d.push(s, b);
        d.assign_ids();
        let (r, _, _) = run(&d);
        let img = r.pages[0].images[0];
        let col = r.pages[0].frames[0].rect;
        assert!((img.rect.w - col.w).abs() < 0.01);
        assert!((img.rect.h / img.rect.w - 0.75).abs() < 0.01);
        let cap = r.pages[0]
            .runs
            .iter()
            .find(|g| g.shaped.text.starts_with("Fig"))
            .unwrap();
        assert!(cap.y > img.rect.bottom());
    }

    #[test]
    fn page_break_starts_a_new_page_and_code_keeps_lines() {
        let mut d = Document::new(setup("A5"), StyleSheet::book(Pt(10.0)));
        let s = d.add_story();
        para(&mut d, s, "Before.");
        d.push_block(s, Role::PageBreak, vec![]);
        d.push_block(
            s,
            Role::Code,
            vec![Run::plain("fn main() {\n    println!(\"hi\");\n}")],
        );
        let (r, _, _) = run(&d);
        assert_eq!(r.pages.len(), 2);
        let ys: Vec<f64> = r.pages[1].runs.iter().map(|g| g.y).collect();
        let mut uniq = ys.clone();
        uniq.dedup();
        assert_eq!(uniq.len(), 3, "three code lines");
        // The indented line starts further right.
        let x_of = |t: &str| {
            r.pages[1]
                .runs
                .iter()
                .find(|g| g.shaped.text.starts_with(t))
                .unwrap()
                .x
        };
        assert!(x_of("println") > x_of("fn") + 10.0);
        assert!(!r.pages[1].rects.is_empty(), "code background");
    }

    #[test]
    fn nested_lists_number_per_level() {
        let mut d = Document::new(setup("A5"), StyleSheet::book(Pt(10.0)));
        let s = d.add_story();
        let item = |lvl| Role::ListItem {
            level: lvl,
            ordered: true,
        };
        d.push_block(s, item(1), vec![Run::plain("one")]);
        d.push_block(s, item(2), vec![Run::plain("sub")]);
        d.push_block(s, item(2), vec![Run::plain("sub")]);
        d.push_block(s, item(1), vec![Run::plain("two")]);
        let (r, _, _) = run(&d);
        let markers: Vec<&str> = r.pages[0]
            .runs
            .iter()
            .map(|g| g.shaped.text.as_str())
            .filter(|t| t.ends_with('.'))
            .collect();
        assert_eq!(markers, vec!["1.", "a.", "b.", "2."]);
    }

    #[test]
    fn links_underlines_and_outline_are_recorded() {
        let mut d = Document::new(setup("A5"), StyleSheet::book(Pt(10.0)));
        let s = d.add_story();
        d.push_block(s, Role::Heading(1), vec![Run::plain("Title")]);
        let mut link = Run::plain("example site");
        link.link = Some("https://example.com".into());
        let mut u = Run::plain(" underlined");
        u.emphasis.underline = true;
        d.push_block(s, Role::Paragraph, vec![Run::plain("See "), link, u]);
        let (r, _, _) = run(&d);
        assert_eq!(r.outline.len(), 1);
        assert_eq!(r.outline[0].title, "Title");
        assert_eq!(r.pages[0].links.len(), 1);
        assert_eq!(r.pages[0].links[0].uri, "https://example.com");
        assert!(
            r.pages[0].links[0].rect.w > 20.0,
            "one area across both words"
        );
        assert_eq!(r.pages[0].rects.len(), 1, "one merged underline");
        let id = d.stories[0].blocks[1].id;
        let (pg, area) = r.find_block(id).unwrap();
        assert_eq!(r.block_at(pg, area.x + 1.0, area.y + 1.0), Some(id));
    }

    fn frame(
        d: &mut Document,
        page: usize,
        rect: [f64; 4],
        story: pm_model::doc::StoryId,
        order: u32,
    ) {
        use pm_model::items::{ItemId, ItemKind, PageItem, Paint};
        let id = ItemId(d.fresh());
        let size = [d.setup.size.width.0, d.setup.size.height.0];
        d.items.push(PageItem {
            id,
            page,
            rect,
            placed_on: size,
            kind: ItemKind::Text {
                story,
                order,
                columns: 1,
                gutter: 0.0,
                inset: 0.0,
            },
            paint: Paint {
                fill: None,
                stroke: None,
                stroke_width: 0.0,
            },
            locked: false,
            wrap: Default::default(),
            standoff: 6.0,
        });
    }

    #[test]
    fn extra_story_threads_through_its_frames_in_order() {
        let mut d = Document::new(setup("A5"), StyleSheet::book(Pt(10.0)));
        let main = d.add_story();
        para(&mut d, main, "Main story.");
        let side = d.add_story();
        for i in 0..12 {
            d.push_block(
                side,
                Role::Paragraph,
                vec![Run::plain(format!("Sidebar {i}. {LONG}"))],
            );
        }
        // Two frames on page 1 (second one listed first to check ordering), one on page 2.
        frame(&mut d, 0, [40.0, 300.0, 150.0, 120.0], side, 2);
        frame(&mut d, 0, [40.0, 60.0, 150.0, 200.0], side, 1);
        frame(&mut d, 1, [40.0, 60.0, 150.0, 400.0], side, 3);
        let (r, book, _) = run(&d);
        assert!(r.pages.len() >= 2, "pages for items exist");
        let pos = |t: &str| {
            r.pages.iter().find_map(|p| {
                p.runs
                    .iter()
                    .find(|g| g.shaped.text.starts_with(t))
                    .map(|g| (p.index, g.y))
            })
        };
        let s0 = pos("Side").unwrap();
        assert_eq!(s0.0, 0);
        assert!(
            s0.1 < 260.0,
            "first paragraph starts in the order-1 frame (top)"
        );
        // Text stays inside its frames.
        for p in &r.pages {
            for g in p.runs.iter().filter(|g| g.x < 200.0 && g.y > 50.0) {
                let right = g.x + book.get(g.font).to_pt(g.shaped.advance, g.size);
                assert!(right <= 190.5, "run {:?} overflows frame", g.shaped.text);
            }
        }
        let thread: Vec<usize> = r
            .pages
            .iter()
            .flat_map(|p| p.frames.iter())
            .filter(|f| f.story == Some(side))
            .map(|f| f.thread_index)
            .collect();
        assert_eq!(thread.len(), 3);
        assert!(
            r.story_overset.iter().any(|(s, n)| *s == side && *n > 0),
            "12 long paragraphs overflow 3 small frames"
        );
    }

    #[test]
    fn shapes_images_and_pinned_items_scale_with_the_page() {
        use pm_model::items::{Fit, ItemId, ItemKind, PageItem, Paint};
        let mut d = Document::new(setup("A4"), StyleSheet::book(Pt(10.0)));
        let s = d.add_story();
        para(&mut d, s, "Hello.");
        let a = d.add_asset("p.png", "image/png", vec![], 200, 100);
        let size = [d.setup.size.width.0, d.setup.size.height.0];
        let id1 = ItemId(d.fresh());
        let id2 = ItemId(d.fresh());
        d.items.push(PageItem {
            id: id1,
            page: 0,
            rect: [100.0, 100.0, 200.0, 200.0],
            placed_on: size,
            kind: ItemKind::Ellipse,
            paint: Paint {
                fill: Some([255, 0, 0]),
                stroke: None,
                stroke_width: 0.0,
            },
            locked: false,
            wrap: Default::default(),
            standoff: 6.0,
        });
        d.items.push(PageItem {
            id: id2,
            page: 0,
            rect: [100.0, 400.0, 100.0, 100.0],
            placed_on: size,
            kind: ItemKind::Image {
                asset: a,
                fit: Fit::Fill,
                offset: [0.0, 0.0],
                scale: 1.0,
            },
            paint: Paint {
                fill: None,
                stroke: None,
                stroke_width: 0.0,
            },
            locked: false,
            wrap: Default::default(),
            standoff: 6.0,
        });
        let (r, _, _) = run(&d);
        assert_eq!(r.pages[0].shapes.len(), 1);
        let im = r.pages[0].images[0];
        assert!(
            (im.rect.h - 100.0).abs() < 1e-6 && (im.rect.w - 200.0).abs() < 1e-6,
            "fill covers the frame"
        );
        assert_eq!(
            im.clip,
            Rect {
                x: 100.0,
                y: 400.0,
                w: 100.0,
                h: 100.0
            }
        );
        // A5 is ~0.707 of A4: the pinned ellipse scales with it.
        d.setup = setup("A5");
        let (r, _, _) = run(&d);
        let e = r.pages[0].shapes[0].rect;
        assert!(
            (e.x - 100.0 * std::f64::consts::FRAC_1_SQRT_2).abs() < 0.5
                && (e.w - 200.0 * std::f64::consts::FRAC_1_SQRT_2).abs() < 0.5,
            "{e:?}"
        );
    }

    #[test]
    fn very_long_words_do_not_crash_layout() {
        let mut d = Document::new(setup("A6"), StyleSheet::book(Pt(10.0)));
        let s = d.add_story();
        let w = "pneumonoultramicroscopicsilicovolcanoconiosis".repeat(3);
        para(&mut d, s, &format!("A {w} word and {w}."));
        let (r, _, _) = run(&d);
        assert!(!r.pages[0].runs.is_empty());
    }

    #[test]
    fn text_jumps_over_wrapped_items() {
        use pm_model::items::{ItemId, ItemKind, PageItem, Paint, Wrap};
        let mut d = Document::new(setup("A5"), StyleSheet::book(Pt(10.0)));
        let s = d.add_story();
        for _ in 0..6 {
            para(&mut d, s, LONG);
        }
        let size = [d.setup.size.width.0, d.setup.size.height.0];
        let id = ItemId(d.fresh());
        let band = [0.0, 150.0, size[0], 100.0];
        d.items.push(PageItem {
            id,
            page: 0,
            rect: band,
            placed_on: size,
            kind: ItemKind::Rect { radius: 0.0 },
            paint: Paint::default(),
            locked: false,
            wrap: Wrap::Auto,
            standoff: 6.0,
        });
        let (r, _, _) = run(&d);
        for g in &r.pages[0].runs {
            assert!(
                g.y < 150.0 - 6.0 + 1.0 || g.y - g.size > 250.0 + 6.0 - 1.0,
                "run {:?} at y {} inside the wrap band",
                g.shaped.text,
                g.y
            );
        }
        assert!(
            r.pages[0].runs.iter().any(|g| g.y > 256.0),
            "text continues below"
        );
    }

    #[test]
    fn text_flows_beside_wrap_around_items() {
        use pm_model::items::{ItemId, ItemKind, PageItem, Paint, Wrap};
        let mut d = Document::new(setup("A5"), StyleSheet::book(Pt(10.0)));
        let s = d.add_story();
        for _ in 0..6 {
            para(&mut d, s, LONG);
        }
        let size = [d.setup.size.width.0, d.setup.size.height.0];
        let col = columns_for_page(&d.setup, 0)[0];
        // A box on the left third of the column, partway down the page.
        let bx = [col.x, 160.0, col.w * 0.35, 90.0];
        let add = |d: &mut Document, page: usize, rect: [f64; 4], wrap: Wrap| {
            let id = ItemId(d.fresh());
            d.items.push(PageItem {
                id,
                page,
                rect,
                placed_on: size,
                kind: ItemKind::Rect { radius: 0.0 },
                paint: Paint::default(),
                locked: false,
                wrap,
                standoff: 6.0,
            });
        };
        add(&mut d, 0, bx, Wrap::Around);
        let words = |r: &LayoutResult| -> usize {
            r.pages
                .iter()
                .flat_map(|p| p.runs.iter())
                .filter(|g| g.shaped.text.chars().any(|c| c.is_alphabetic()))
                .count()
        };
        let (r, _, _) = run(&d);
        let ob = Rect {
            x: bx[0] - 6.0,
            y: bx[1] - 6.0,
            w: bx[2] + 12.0,
            h: bx[3] + 12.0,
        };
        let mut beside = 0;
        for g in &r.pages[0].runs {
            let (top, bottom) = (g.y - g.size * 0.75, g.y + g.size * 0.2);
            if bottom > ob.y && top < ob.bottom() {
                assert!(
                    g.x >= ob.right() - 0.5,
                    "run {:?} at x {} overlaps the item (right edge {})",
                    g.shaped.text,
                    g.x,
                    ob.right()
                );
                beside += 1;
            }
        }
        assert!(beside > 10, "text runs beside the item, not just below it");
        // Nothing is lost compared with no wrap at all.
        let mut plain = d.clone();
        plain.items[0].wrap = Wrap::None;
        let (r0, _, _) = run(&plain);
        assert!(
            words(&r) >= words(&r0) - 3,
            "{} vs {}",
            words(&r),
            words(&r0)
        );
        // An item on the right side: text stays to its left.
        let mut d2 = d.clone();
        d2.items[0].rect = [col.right() - col.w * 0.35, 160.0, col.w * 0.35, 90.0];
        let (r2, _, _) = run(&d2);
        let left_edge = col.right() - col.w * 0.35 - 6.0;
        for g in &r2.pages[0].runs {
            let (top, bottom) = (g.y - g.size * 0.75, g.y + g.size * 0.2);
            if bottom > 154.0 && top < 256.0 {
                assert!(
                    g.x < left_edge,
                    "run {:?} starts right of the item",
                    g.shaped.text
                );
            }
        }
    }

    fn body_fonts(r: &LayoutResult) -> std::collections::BTreeSet<FontId> {
        r.pages
            .iter()
            .flat_map(|p| p.runs.iter())
            .map(|g| g.font)
            .collect()
    }

    #[test]
    fn named_families_and_missing_font_substitution() {
        let src = "Plain body text set in a family chosen by name.";
        let mut styles = StyleSheet::book(Pt(10.0));
        // Bundled fonts are registered by name, so this is machine-independent.
        styles.body.family_name = Some("inter".into());
        let doc = Document::from_simple_markdown(setup("A5"), styles.clone(), src);
        let mut book = FontBook::default();
        let fonts = load_bundled(&mut book).unwrap();
        let mut cache = LayoutCache::default();
        let opts = FlowOptions {
            folios: false,
            running_heads: false,
            ..FlowOptions::default()
        };
        let r = layout(&doc, &book, &fonts, &mut cache, &opts);
        assert_eq!(
            body_fonts(&r).into_iter().collect::<Vec<_>>(),
            vec![fonts.sans.regular]
        );
        assert!(cache.missing_fonts().is_empty());

        // A family nobody has: generic fallback, and the name is reported.
        styles.body.family_name = Some("Nonexistent Garamond".into());
        styles.body.family = DocFamily::Mono;
        let doc = Document::from_simple_markdown(setup("A5"), styles.clone(), src);
        let r = layout(&doc, &book, &fonts, &mut cache, &opts);
        assert_eq!(
            body_fonts(&r).into_iter().collect::<Vec<_>>(),
            vec![fonts.mono.regular]
        );
        assert_eq!(cache.missing_fonts(), vec!["Nonexistent Garamond"]);

        // Once the family is available (here: registered), it is used and the
        // report clears on the next layout.
        book.register_family("Nonexistent Garamond", fonts.serif);
        cache = LayoutCache::default();
        let r = layout(&doc, &book, &fonts, &mut cache, &opts);
        assert_eq!(
            body_fonts(&r).into_iter().collect::<Vec<_>>(),
            vec![fonts.serif.regular]
        );
        assert!(cache.missing_fonts().is_empty());

        // Character styles can name families too; missing ones fall back to the paragraph's.
        styles.body.family_name = None;
        styles.body.family = DocFamily::Serif;
        styles.char_styles.push(CharStyle {
            name: "Label".into(),
            family_name: Some("JetBrains Mono".into()),
            ..CharStyle::default()
        });
        styles.char_styles.push(CharStyle {
            name: "Lost".into(),
            family_name: Some("Lost Sans".into()),
            ..CharStyle::default()
        });
        let mut doc = Document::from_simple_markdown(setup("A5"), styles, "x");
        doc.stories[0].blocks[0].runs = vec![
            Run {
                char_style: Some("Label".into()),
                ..Run::plain("code ")
            },
            Run {
                char_style: Some("Lost".into()),
                ..Run::plain("lost ")
            },
            Run::plain("plain"),
        ];
        let r = layout(&doc, &book, &fonts, &mut cache, &opts);
        let f = body_fonts(&r);
        assert!(f.contains(&fonts.mono.regular) && f.contains(&fonts.serif.regular));
        assert_eq!(f.len(), 2);
        assert_eq!(cache.missing_fonts(), vec!["Lost Sans"]);
    }

    #[test]
    fn tracking_and_baseline_shift_reach_the_display_list() {
        let src = sample_text(1);
        let styles = StyleSheet::book(Pt(10.0));
        let plain = Document::from_simple_markdown(setup("A5"), styles.clone(), &src);
        let (r0, book, _) = run(&plain);
        let mut tracked = styles.clone();
        tracked.body.tracking = 60.0;
        let doc = Document::from_simple_markdown(setup("A5"), tracked, &src);
        let (r1, _, _) = run(&doc);
        let lines = |r: &LayoutResult| {
            r.pages
                .iter()
                .map(|p| {
                    let mut ys: Vec<u64> = p.runs.iter().map(|g| g.y.to_bits()).collect();
                    ys.sort_unstable();
                    ys.dedup();
                    ys.len()
                })
                .sum::<usize>()
        };
        assert!(lines(&r1) > lines(&r0), "{} vs {}", lines(&r1), lines(&r0));
        // Advances include tracking, so the PDF writer's TJ adjustments carry it.
        let g = r1.pages[0]
            .runs
            .iter()
            .find(|g| g.shaped.text == "text")
            .unwrap();
        let font = book.get(g.font);
        let shaped: i32 = g.shaped.glyphs.iter().map(|x| x.x_advance).sum();
        let natural: i32 = g
            .shaped
            .glyphs
            .iter()
            .map(|x| font.glyph_advance(x.id) as i32)
            .sum();
        let per_glyph = font.tracking_units(60.0) - 20; // allow for kerning
        assert!(shaped >= natural + per_glyph * g.shaped.glyphs.len() as i32);

        // Baseline shift: +3 pt moves the run up by 3 pt.
        let mut styles = StyleSheet::book(Pt(10.0));
        styles.char_styles.push(CharStyle {
            name: "Up".into(),
            baseline_shift: Some(3.0),
            ..CharStyle::default()
        });
        let mut doc = Document::from_simple_markdown(setup("A5"), styles, "x");
        doc.stories[0].blocks[0].runs = vec![
            Run::plain("base "),
            Run {
                char_style: Some("Up".into()),
                ..Run::plain("raised")
            },
        ];
        let (r, _, _) = run(&doc);
        let y = |t: &str| {
            r.pages[0]
                .runs
                .iter()
                .find(|g| g.shaped.text == t)
                .unwrap()
                .y
        };
        assert!((y("base") - y("raised") - 3.0).abs() < 1e-6);
    }

    #[test]
    fn paragraph_language_controls_hyphenation() {
        let src = "Donaudampfschifffahrtsgesellschaft Silbentrennungsalgorithmus \
                   Rechtsschutzversicherungsgesellschaften Nahrungsmittelunverträglichkeit \
                   Geschwindigkeitsbegrenzung Haftpflichtversicherung";
        let mut styles = StyleSheet::book(Pt(10.0));
        styles.body.first_line_indent = Pt::ZERO;
        let mut doc = Document::from_simple_markdown(setup("4 × 4 in"), styles.clone(), src);
        doc.meta.language = "de-DE".into();
        let (r, _, _) = run(&doc);
        let hyphens = |r: &LayoutResult| {
            r.pages
                .iter()
                .flat_map(|p| p.runs.iter())
                .filter(|g| g.shaped.text == "-")
                .count()
        };
        assert!(hyphens(&r) > 0);
        // The paragraph's own language wins over the document's.
        styles.body.language = Some("ja".into());
        let mut doc = Document::from_simple_markdown(setup("4 × 4 in"), styles, src);
        doc.meta.language = "de-DE".into();
        let (r, _, _) = run(&doc);
        assert_eq!(hyphens(&r), 0);
    }

    #[test]
    fn table_of_contents_with_right_tab_and_dot_leaders() {
        use pm_model::doc::{TabAlign as A, TabLeader as L, TabStop as T};
        let mut styles = StyleSheet::book(Pt(10.0));
        styles.body.first_line_indent = Pt::ZERO;
        styles.body.align = DocAlign::Left;
        let col = columns_for_page(&setup("A5"), 0)[0];
        styles.body.tabs = vec![T {
            position: Pt(col.w),
            align: A::Right,
            leader: L::Dots,
            decimal: None,
        }];
        let doc = Document::from_simple_markdown(
            setup("A5"),
            styles,
            "Introduction\t1\n\nThe longer second chapter\t23\n\nIndex\t301",
        );
        let opts = FlowOptions {
            folios: false,
            running_heads: false,
            ..FlowOptions::default()
        };
        let mut book = FontBook::default();
        let fonts = load_bundled(&mut book).unwrap();
        let r = layout(&doc, &book, &fonts, &mut LayoutCache::default(), &opts);
        let runs = &r.pages[0].runs;
        for n in ["1", "23", "301"] {
            let g = runs.iter().find(|g| g.shaped.text == n).unwrap();
            let right = g.x + book.get(g.font).to_pt(g.shaped.advance, g.size);
            assert!((right - col.right()).abs() < 1e-6, "{n} ends at {right}");
        }
        assert_eq!(
            runs.iter()
                .filter(|g| g.shaped.text.starts_with("..."))
                .count(),
            3
        );
    }

    #[test]
    fn generated_contents_shows_live_page_numbers() {
        let mut st = StyleSheet::book(Pt(10.0));
        st.headings[0].break_before = true;
        let mut d = Document::new(setup("A5"), st);
        let s = d.add_story();
        d.push_block(s, Role::Heading(1), vec![Run::plain("The Book")]);
        let toc = d.push_block(s, Role::Heading(1), vec![Run::plain("Contents")]);
        let mut chapters = Vec::new();
        for name in ["Alpha", "Bravo", "Charlie"] {
            chapters.push(d.push_block(s, Role::Heading(1), vec![Run::plain(name)]));
            for _ in 0..6 {
                para(&mut d, s, LONG);
            }
        }
        d.assign_ids();
        d.toc = Some(pm_model::doc::Toc {
            heading: toc,
            depth: 1,
        });
        let (r, _, _) = run(&d);
        let contents_page = r.find_block(toc).unwrap().0;
        let runs = &r.pages[contents_page].runs;
        for (name, id) in ["Alpha", "Bravo", "Charlie"].iter().zip(&chapters) {
            let (p, _) = r.find_block(*id).unwrap();
            let entry = runs
                .iter()
                .find(|g| g.shaped.text.starts_with(name))
                .unwrap_or_else(|| panic!("{name} listed"));
            let num = runs
                .iter()
                .filter(|g| (g.y - entry.y).abs() < 0.1)
                .max_by(|a, b| a.x.total_cmp(&b.x))
                .unwrap();
            assert_eq!(num.shaped.text, r.pages[p].label, "{name} page number");
        }
        assert!(!runs.iter().any(|g| g.shaped.text.contains("000")));
    }

    #[test]
    fn short_paragraph_makes_room_for_its_drop_cap() {
        let mut st = StyleSheet::book(Pt(10.0));
        st.headings[0].drop_cap_lines = 3;
        let mut d = Document::new(setup("A5"), st);
        let s = d.add_story();
        d.push_block(s, Role::Heading(1), vec![Run::plain("One")]);
        para(&mut d, s, "Tiny.");
        para(&mut d, s, "Next paragraph starts here.");
        d.assign_ids();
        let (r, _, _) = run(&d);
        let p = &r.pages[0];
        let cap = p.runs.iter().find(|g| g.shaped.text == "T").expect("cap");
        let next = p
            .runs
            .iter()
            .find(|g| g.shaped.text.starts_with("Next"))
            .unwrap();
        assert!(
            next.y - next.size > cap.y,
            "next paragraph (baseline {}) runs into the cap (baseline {})",
            next.y,
            cap.y
        );
    }

    #[test]
    fn subtitle_and_dialogue_still_open_the_chapter_with_a_drop_cap() {
        let mut st = StyleSheet::book(Pt(10.0));
        st.headings[0].drop_cap_lines = 3;
        st.custom = pm_model::stylepack::block_styles(&st);
        let mut d = Document::new(setup("A5"), st);
        let s = d.add_story();
        d.push_block(s, Role::Heading(1), vec![Run::plain("One")]);
        let sub = d.push_block(s, Role::Paragraph, vec![Run::plain("The Storm")]);
        let dlg = d.push_block(
            s,
            Role::Paragraph,
            vec![Run::plain(
                "Come in, she said, and the kettle sang on the stove all evening long.",
            )],
        );
        for (id, name) in [(sub, "Chapter subtitle"), (dlg, "Dialogue")] {
            let mut b = d.block(id).unwrap().clone();
            b.style = Some(name.into());
            pm_model::edit::Command::ReplaceBlock { block: Box::new(b) }
                .apply(&mut d)
                .unwrap();
        }
        d.assign_ids();
        let (r, _, _) = run(&d);
        let p = &r.pages[0];
        assert!(
            p.runs.iter().any(|g| g.shaped.text == "C"),
            "dialogue after the subtitle gets the drop cap"
        );
    }

    #[test]
    fn manuscript_features_scene_breaks_hidden_recto_sink_dropcap_roman() {
        use pm_model::doc::{Numbering, Section, SectionKind};
        let mut st = StyleSheet::book(Pt(10.0));
        st.headings[0].start_recto = true;
        st.headings[0].sink = Pt(120.0);
        st.headings[0].drop_cap_lines = 3;
        let mut s0 = setup("A5");
        s0.facing_pages = true;
        let mut d = Document::new(s0, st);
        let s = d.add_story();
        let pre = d.push_block(s, Role::Heading(2), vec![Run::plain("Preface")]);
        para(&mut d, s, "A short preface.");
        let mut note = Block::new(
            BlockId(0),
            Role::Paragraph,
            vec![Run::plain("TK check dates")],
        );
        note.hidden = true;
        d.push(s, note);
        let ch = d.push_block(s, Role::Heading(1), vec![Run::plain("One")]);
        para(&mut d, s, &format!("Once upon a time. {LONG}"));
        d.push_block(s, Role::SceneBreak, vec![]);
        para(&mut d, s, LONG);
        d.assign_ids();
        d.sections = vec![
            Section {
                start: pre,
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
        let (r, _, _) = run(&d);
        let all: String = r
            .pages
            .iter()
            .flat_map(|p| p.runs.iter())
            .map(|g| g.shaped.text.as_str())
            .collect();
        assert!(!all.contains("TK"), "hidden note printed");
        // Preface on page 1 (recto), chapter must start on page 3 (next recto): page 2 is blank.
        let (cp, _) = r.find_block(ch).unwrap();
        assert_eq!(cp % 2, 0, "chapter on a recto (even index)");
        assert!(r.pages[1].runs.is_empty(), "blank verso before the chapter");
        // Sink: the chapter heading sits low on its page.
        let h = r.pages[cp]
            .runs
            .iter()
            .find(|g| g.shaped.text == "One")
            .unwrap();
        assert!(h.y > r.pages[cp].margins.y + 120.0);
        // Drop cap: a big "O" and the paragraph indented beside it.
        let cap = r.pages[cp]
            .runs
            .iter()
            .find(|g| g.shaped.text == "O")
            .expect("drop cap");
        assert!(cap.size > 25.0, "cap size {}", cap.size);
        assert!(r.pages[cp]
            .runs
            .iter()
            .any(|g| g.shaped.text.starts_with("nce")));
        // Scene break ornament, centred.
        let (pi, orn) = r
            .pages
            .iter()
            .enumerate()
            .find_map(|(i, p)| {
                p.runs
                    .iter()
                    .find(|g| g.shaped.text.contains('*'))
                    .map(|g| (i, g))
            })
            .expect("ornament");
        let stars: Vec<f64> = r.pages[pi]
            .runs
            .iter()
            .filter(|g| g.y == orn.y)
            .map(|g| g.x)
            .collect();
        let mid = (stars.iter().cloned().fold(f64::MAX, f64::min)
            + stars.iter().cloned().fold(f64::MIN, f64::max))
            / 2.0;
        let col = r.pages[pi].frames[0].rect;
        assert!(
            (mid - (col.x + col.w / 2.0)).abs() < 12.0,
            "ornament centred: {mid} stars {stars:?} col {col:?}"
        );
        // Folios: i for the preface, none on the blank page, 1 for the chapter.
        assert_eq!(r.pages[0].folio[0].shaped.text, "i");
        assert!(r.pages[1].folio.is_empty());
        assert_eq!(r.pages[cp].folio[0].shaped.text, "1");
    }
}
