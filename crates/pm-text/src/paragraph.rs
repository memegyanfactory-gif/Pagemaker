//! Turn styled text into composed lines: shaping → items → Knuth–Plass → set lines.
//!
//! Tabs (TYPO-06): a tab is a box whose width takes the text to the next tab
//! stop. Widths are first worked out from the start of the paragraph (or the
//! last forced line break) so the breaker sees them; when the line is set, tabs
//! in ragged (left/centre/right) lines are measured again from the line's real
//! start, so text that wrapped before a tab still aligns. In justified lines tabs
//! keep their first width and act as fixed boxes. Leaders (dots, dashes,
//! underline) fill the tab's space.

use std::hash::{Hash, Hasher};
use std::sync::Arc;

use crate::compose::{break_lines, finish, Item, Params, FORCE_BREAK, NO_BREAK};
use crate::font::{Features, FontBook, FontId, Glyph, ShapeOpts, Shaped};
use crate::lang;

/// Horizontal alignment of a paragraph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Justify,
    Center,
    Right,
}

/// Underline decoration flag for [`TextRun::deco`].
pub const UNDERLINE: u8 = 1;
/// Strike-through decoration flag for [`TextRun::deco`].
pub const STRIKE: u8 = 2;

/// A run of text in one font.
#[derive(Debug, Clone, PartialEq)]
pub struct TextRun {
    pub text: String,
    pub font: FontId,
    /// Size relative to the paragraph size (superscript ~ 0.65).
    pub scale: f64,
    /// Baseline shift in ems of the paragraph size, positive = up.
    pub rise: f64,
    /// sRGB colour.
    pub color: [u8; 3],
    /// [`UNDERLINE`] | [`STRIKE`].
    pub deco: u8,
    /// Caller-defined tag copied to every fragment (link index, note id, ...); 0 = none.
    pub tag: u32,
    /// Letter spacing in thousandths of an em (TYPO-02).
    pub tracking: f64,
    /// Extra OpenType features (small caps, old-style figures; TYPO-07).
    pub features: Features,
}

impl TextRun {
    pub fn new(text: impl Into<String>, font: FontId) -> TextRun {
        TextRun {
            text: text.into(),
            font,
            scale: 1.0,
            rise: 0.0,
            color: [0x1a, 0x1a, 0x1a],
            deco: 0,
            tag: 0,
            tracking: 0.0,
            features: Features::NONE,
        }
    }

    /// Small capitals: the font's real `smcp` glyphs when it has them, otherwise
    /// capitals at 80 % size (the fallback PageMaker used).
    pub fn set_small_caps(&mut self, book: &FontBook) {
        if book.get(self.font).has_feature(b"smcp") {
            self.features = self.features.with(Features::SMALL_CAPS);
        } else {
            self.text = self.text.to_uppercase();
            self.scale *= 0.8;
        }
    }

    fn shape_opts(&self) -> ShapeOpts {
        ShapeOpts {
            tracking: self.tracking,
            features: self.features,
        }
    }
}

impl Hash for TextRun {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.text.hash(h);
        self.font.hash(h);
        self.scale.to_bits().hash(h);
        self.rise.to_bits().hash(h);
        self.color.hash(h);
        self.deco.hash(h);
        self.tag.hash(h);
        self.tracking.to_bits().hash(h);
        self.features.hash(h);
    }
}

/// How text lines up at a tab stop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TabAlign {
    /// Text starts at the stop.
    Left,
    /// Text is centred on the stop.
    Center,
    /// Text ends at the stop (page numbers in a table of contents).
    Right,
    /// The first given character (decimal separator) sits at the stop.
    Decimal(char),
}

/// What fills the space a tab takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Leader {
    None,
    Dots,
    Dashes,
    Underline,
}

/// A tab stop, `position` in points from the left edge of the column (the same
/// origin as the left indent).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabStop {
    pub position: f64,
    pub align: TabAlign,
    pub leader: Leader,
}

impl TabStop {
    pub fn left(position: f64) -> TabStop {
        TabStop {
            position,
            align: TabAlign::Left,
            leader: Leader::None,
        }
    }
}

/// Spacing of the default tab stops when a paragraph defines none past a point.
pub const DEFAULT_TAB_INTERVAL: f64 = 36.0;

/// Everything the composer needs to set one paragraph.
#[derive(Debug, Clone, PartialEq)]
pub struct ParagraphSpec {
    /// Lines more (positive) or fewer (negative) than the optimum (\looseness).
    pub looseness: i8,
    pub runs: Vec<TextRun>,
    pub size: f64,
    pub align: Align,
    pub first_line_indent: f64,
    pub left_indent: f64,
    pub hyphenate: bool,
    /// Bullet or number hung in the left indent (lists).
    pub marker: Option<TextRun>,
    /// BCP 47 tag; selects hyphenation patterns (TYPO-04). Empty = English.
    pub language: String,
    /// Tab stops, any order; past the last one, stops every [`DEFAULT_TAB_INTERVAL`].
    pub tabs: Vec<TabStop>,
}

impl Default for ParagraphSpec {
    fn default() -> Self {
        ParagraphSpec {
            looseness: 0,
            runs: Vec::new(),
            size: 10.0,
            align: Align::Left,
            first_line_indent: 0.0,
            left_indent: 0.0,
            hyphenate: false,
            marker: None,
            language: String::new(),
            tabs: Vec::new(),
        }
    }
}

/// Hashes everything that affects composition (for paragraph caches, LAY-10).
impl Hash for ParagraphSpec {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.looseness.hash(h);
        self.runs.hash(h);
        self.size.to_bits().hash(h);
        (self.align as u8).hash(h);
        self.first_line_indent.to_bits().hash(h);
        self.left_indent.to_bits().hash(h);
        self.hyphenate.hash(h);
        self.marker
            .as_ref()
            .map(|m| (&m.text, m.font, m.color))
            .hash(h);
        self.language.hash(h);
        for t in &self.tabs {
            t.position.to_bits().hash(h);
            match t.align {
                TabAlign::Left => 0u32.hash(h),
                TabAlign::Center => 1u32.hash(h),
                TabAlign::Right => 2u32.hash(h),
                TabAlign::Decimal(c) => (3u32, c).hash(h),
            }
            t.leader.hash(h);
        }
    }
}

/// A shaped piece of text placed on a line.
#[derive(Debug, Clone, PartialEq)]
pub struct Fragment {
    /// Distance from the line's left edge, in points.
    pub x: f64,
    pub font: FontId,
    pub size: f64,
    pub shaped: Arc<Shaped>,
    /// Baseline shift in points, positive = up.
    pub rise: f64,
    pub color: [u8; 3],
    pub deco: u8,
    pub tag: u32,
}

/// One composed line.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub fragments: Vec<Fragment>,
    /// Width the line was set to.
    pub width: f64,
    /// Adjustment ratio used (0 = natural spacing).
    pub ratio: f64,
    pub hyphenated: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct Piece {
    font: FontId,
    shaped: Arc<Shaped>,
    size: f64,
    rise: f64,
    color: [u8; 3],
    deco: u8,
    tag: u32,
    /// `Some(leader)` marks a tab box.
    tab: Option<Leader>,
}

impl Piece {
    fn fragment(&self, x: f64) -> Fragment {
        Fragment {
            x,
            font: self.font,
            size: self.size,
            shaped: self.shaped.clone(),
            rise: self.rise,
            color: self.color,
            deco: self.deco,
            tag: self.tag,
        }
    }
}

const MIN_WORD_FOR_HYPHENATION: usize = 5;
#[cfg(test)]
const HYPHEN_LEFT_MIN: usize = 2;
#[cfg(test)]
const HYPHEN_RIGHT_MIN: usize = 3;
const HYPHEN_PENALTY: f64 = 50.0;

/// Split a word into syllables at allowed hyphenation points for a language
/// (`None` = no hyphenation patterns for it).
fn syllables(word: &str, lang: Option<(hypher::Lang, usize, usize)>) -> Vec<&str> {
    let Some((lang, left, right)) = lang else {
        return vec![word];
    };
    let letters = word.chars().count();
    if letters < MIN_WORD_FOR_HYPHENATION || !word.chars().all(char::is_alphabetic) {
        return vec![word];
    }
    hypher::hyphenate_bounded(word, lang, left, right).collect()
}

fn split_punct(word: &str) -> (&str, &str, &str) {
    let core_start = word.find(char::is_alphabetic).unwrap_or(word.len());
    let core_end = word
        .rfind(char::is_alphabetic)
        .map(|i| i + word[i..].chars().next().unwrap().len_utf8())
        .unwrap_or(core_start);
    (
        &word[..core_start],
        &word[core_start..core_end],
        &word[core_end..],
    )
}

fn build_items(book: &FontBook, spec: &ParagraphSpec) -> Vec<Item<Piece>> {
    let justify = spec.align == Align::Justify;
    let mut items: Vec<Item<Piece>> = Vec::new();
    if spec.first_line_indent != 0.0 {
        items.push(Item::Glue {
            width: spec.first_line_indent,
            stretch: 0.0,
            shrink: 0.0,
        });
    }
    let lang = if spec.hyphenate {
        lang::hyphenation(&spec.language)
    } else {
        None
    };
    let mut has_tabs = false;
    // Whether whitespace separates the next word from the previous one.
    let mut space_pending = false;
    for run in &spec.runs {
        let font = book.get(run.font);
        let size = spec.size * run.scale;
        let opts = run.shape_opts();
        let shape = |text: &str| book.shape_with(run.font, text, &opts);
        let space = font.to_pt(shape(" ").advance, size);
        let hyphen = shape("-");
        let hyphen_w = font.to_pt(hyphen.advance, size);
        let pt = |s: &Shaped| font.to_pt(s.advance, size);
        let piece = |shaped: Arc<Shaped>| Piece {
            font: run.font,
            shaped,
            size,
            rise: run.rise * spec.size,
            color: run.color,
            deco: run.deco,
            tag: run.tag,
            tab: None,
        };
        if run.text.starts_with(is_break_space) && !run.text.starts_with(['\n', '\t']) {
            space_pending = true;
        }
        for (seg_i, segment) in run.text.split('\n').enumerate() {
            if seg_i > 0 {
                // Forced line break (soft return / code line).
                items.push(Item::Penalty {
                    width: 0.0,
                    penalty: NO_BREAK,
                    flagged: false,
                    content: None,
                });
                items.push(Item::Glue {
                    width: 0.0,
                    stretch: 1e9,
                    shrink: 0.0,
                });
                items.push(Item::Penalty {
                    width: 0.0,
                    penalty: FORCE_BREAK,
                    flagged: false,
                    content: None,
                });
                space_pending = false;
                // Keep leading indentation on the new line (code).
                let lead = segment.chars().take_while(|c| *c == ' ').count();
                if lead > 0 {
                    items.push(Item::Box {
                        width: space * lead as f64,
                        content: piece(book.shape(run.font, "")),
                    });
                }
            }
            let parts = segment.split('\t').count();
            for (part_i, part) in segment.split('\t').enumerate() {
                if part_i > 0 {
                    // A tab: width resolved below; spaces next to it are absorbed.
                    has_tabs = true;
                    items.push(Item::Box {
                        width: 0.0,
                        content: Piece {
                            tab: Some(Leader::None),
                            ..piece(book.shape(run.font, ""))
                        },
                    });
                    space_pending = false;
                }
                for word in part.split(is_break_space).filter(|w| !w.is_empty()) {
                    if space_pending && matches!(items.last(), Some(Item::Box { .. })) {
                        if justify {
                            items.push(Item::Glue {
                                width: space,
                                stretch: space * 0.5,
                                shrink: space * 0.33,
                            });
                        } else {
                            // Knuth's ragged-right trick: the stretch is only usable at a line end.
                            let rag = size * 3.0;
                            items.push(Item::Glue {
                                width: 0.0,
                                stretch: rag,
                                shrink: 0.0,
                            });
                            items.push(Item::Penalty {
                                width: 0.0,
                                penalty: 0.0,
                                flagged: false,
                                content: None,
                            });
                            items.push(Item::Glue {
                                width: space,
                                stretch: -rag,
                                shrink: 0.0,
                            });
                        }
                    }
                    space_pending = true;

                    let (pre, core, post) = split_punct(word);
                    let sy = syllables(core, lang);
                    if sy.len() <= 1 {
                        let shaped = shape_word(book, run.font, word, &opts);
                        items.push(Item::Box {
                            width: pt(&shaped),
                            content: piece(shaped),
                        });
                        continue;
                    }
                    let last = sy.len() - 1;
                    for (k, syl) in sy.iter().enumerate() {
                        let text = match (k == 0, k == last) {
                            (true, _) => format!("{pre}{syl}"),
                            (_, true) => format!("{syl}{post}"),
                            _ => (*syl).to_string(),
                        };
                        if k > 0 {
                            items.push(Item::Penalty {
                                width: hyphen_w,
                                penalty: HYPHEN_PENALTY,
                                flagged: true,
                                content: Some(piece(hyphen.clone())),
                            });
                        }
                        let shaped = shape_word(book, run.font, &text, &opts);
                        items.push(Item::Box {
                            width: pt(&shaped),
                            content: piece(shaped),
                        });
                    }
                }
                space_pending = if part_i + 1 < parts {
                    false
                } else if part_i > 0 && part.chars().all(is_break_space) {
                    // Only spaces after a tab: absorbed by the tab.
                    false
                } else {
                    part.ends_with(is_break_space)
                };
            }
        }
    }
    finish(&mut items);
    if has_tabs {
        resolve_tabs(book, spec, &mut items);
    }
    items
}

/// Whitespace where a line may break (not no-break, narrow no-break or figure spaces).
fn is_break_space(c: char) -> bool {
    c.is_whitespace() && !matches!(c, '\u{a0}' | '\u{202f}' | '\u{2007}') && c != '\t'
}

/// Shape a word; no-break spaces the font lacks are drawn as (thin) spaces.
fn shape_word(book: &FontBook, font: FontId, text: &str, opts: &ShapeOpts) -> Arc<Shaped> {
    if text.contains(['\u{a0}', '\u{202f}', '\u{2007}']) {
        let f = book.get(font);
        let fixed: String = text
            .chars()
            .map(|c| match c {
                '\u{a0}' | '\u{202f}' | '\u{2007}' if !f.has_char(c) => {
                    if c == '\u{202f}' && f.has_char('\u{2009}') {
                        '\u{2009}'
                    } else {
                        ' '
                    }
                }
                c => c,
            })
            .collect();
        if fixed != text {
            let mut shaped = (*book.shape_with(font, &fixed, opts)).clone();
            // Keep the source text (copy/paste, search) with its no-break spaces;
            // byte lengths differ, so clusters are remapped char by char.
            remap_clusters(&mut shaped, &fixed, text);
            shaped.text = text.to_string();
            return Arc::new(shaped);
        }
    }
    book.shape_with(font, text, opts)
}

fn remap_clusters(shaped: &mut Shaped, from: &str, to: &str) {
    let map: Vec<(usize, usize)> = from
        .char_indices()
        .map(|(i, _)| i)
        .zip(to.char_indices().map(|(i, _)| i))
        .collect();
    for g in &mut shaped.glyphs {
        if let Ok(k) = map.binary_search_by_key(&(g.cluster as usize), |m| m.0) {
            g.cluster = map[k].1 as u32;
        }
    }
}

/// The tab stop after line position `x` (points from the line start, i.e.
/// after the left indent).
fn next_stop(spec: &ParagraphSpec, x: f64) -> TabStop {
    let col = x + spec.left_indent;
    let explicit = spec
        .tabs
        .iter()
        .filter(|t| t.position > col + 0.01)
        .min_by(|a, b| a.position.total_cmp(&b.position));
    let mut stop = *explicit.unwrap_or(&TabStop::left(
        ((col / DEFAULT_TAB_INTERVAL).floor() + 1.0) * DEFAULT_TAB_INTERVAL,
    ));
    stop.position -= spec.left_indent;
    stop
}

/// Width of a tab at item `i` starting at line position `x`: measures the text
/// after it (up to the next tab, forced break or `end`). `ratio` (if any) is
/// applied to glue as in the set line.
fn tab_width(
    book: &FontBook,
    spec: &ParagraphSpec,
    items: &[Item<Piece>],
    i: usize,
    end: usize,
    x: f64,
    ratio: f64,
) -> (f64, Leader) {
    let stop = next_stop(spec, x);
    let decimal = match stop.align {
        TabAlign::Left => return ((stop.position - x).max(0.0), stop.leader),
        TabAlign::Decimal(c) => Some(c),
        _ => None,
    };
    let (mut total, mut before_decimal) = (0.0, None);
    for it in items.iter().take(end).skip(i + 1) {
        match it {
            Item::Box { width, content } => {
                if content.tab.is_some() {
                    break;
                }
                if let (Some(c), None) = (decimal, before_decimal) {
                    if let Some(pos) = content.shaped.text.find(c) {
                        let font = book.get(content.font);
                        let units: i32 = content
                            .shaped
                            .glyphs
                            .iter()
                            .filter(|g| (g.cluster as usize) < pos)
                            .map(|g| g.x_advance)
                            .sum();
                        before_decimal = Some(total + font.to_pt(units, content.size));
                    }
                }
                total += width;
            }
            Item::Glue {
                width,
                stretch,
                shrink,
            } => {
                // The paragraph's final fill glue is not part of the text.
                if *stretch < 1e8 {
                    total += width
                        + if ratio >= 0.0 {
                            ratio * stretch
                        } else {
                            ratio * shrink
                        };
                }
            }
            Item::Penalty { penalty, .. } => {
                if *penalty <= FORCE_BREAK {
                    break;
                }
            }
        }
    }
    let used = match stop.align {
        TabAlign::Center => total / 2.0,
        TabAlign::Decimal(_) => before_decimal.unwrap_or(total),
        _ => total,
    };
    ((stop.position - x - used).max(0.0), stop.leader)
}

/// First-pass tab widths, measured from the start of the paragraph or the last
/// forced break, so the line breaker sees realistic widths.
fn resolve_tabs(book: &FontBook, spec: &ParagraphSpec, items: &mut [Item<Piece>]) {
    let mut x = 0.0;
    for i in 0..items.len() {
        match &items[i] {
            Item::Box { width, content } => {
                if content.tab.is_some() {
                    let (w, leader) = tab_width(book, spec, items, i, items.len(), x, 0.0);
                    if let Item::Box { width, content } = &mut items[i] {
                        *width = w;
                        content.tab = Some(leader);
                    }
                    x += w;
                } else {
                    x += width;
                }
            }
            Item::Glue { width, .. } => x += width,
            Item::Penalty { penalty, .. } => {
                if *penalty <= FORCE_BREAK {
                    x = 0.0;
                }
            }
        }
    }
}

/// A fragment of leader glyphs filling `x0..x1` (line coordinates).
fn leader_fragment(
    book: &FontBook,
    piece: &Piece,
    leader: Leader,
    x0: f64,
    x1: f64,
) -> Option<Fragment> {
    let (ch, gap, pitch_em) = match leader {
        Leader::None => return None,
        Leader::Dots => (".", 0.3, 0.3),
        Leader::Dashes => ("-", 0.3, 0.15),
        Leader::Underline => (" ", 0.0, 0.0),
    };
    let size = piece.size;
    let font = book.get(piece.font);
    let unit = book.shape(piece.font, ch);
    let g = *unit.glyphs.first()?;
    let to_units = |pt: f64| (pt * font.units_per_em as f64 / size).round() as i32;
    let (start, glyphs) = if leader == Leader::Underline {
        let w = to_units(x1 - x0);
        (x0, vec![Glyph { x_advance: w, ..g }])
    } else {
        let pitch = font.to_pt(g.x_advance, size) + size * pitch_em;
        let gap = size * gap;
        // Align leaders on a grid so the dots of neighbouring lines line up.
        let start = ((x0 + gap) / pitch).ceil() * pitch;
        let n = ((x1 - gap - start) / pitch).floor().max(0.0) as usize;
        if n == 0 {
            return None;
        }
        let adv = to_units(pitch);
        let glyphs = (0..n)
            .map(|k| Glyph {
                x_advance: adv,
                cluster: k as u32,
                ..g
            })
            .collect();
        (start, glyphs)
    };
    let advance = glyphs.iter().map(|g| g.x_advance).sum();
    let text = if leader == Leader::Underline {
        " ".to_string()
    } else {
        ch.repeat(glyphs.len())
    };
    Some(Fragment {
        x: start,
        font: piece.font,
        size,
        shaped: Arc::new(Shaped {
            text,
            glyphs,
            advance,
        }),
        rise: piece.rise,
        color: piece.color,
        deco: if leader == Leader::Underline {
            UNDERLINE
        } else {
            0
        },
        tag: piece.tag,
    })
}

/// Compose a paragraph. `line_width(i)` gives the measure of line `i` *including*
/// the left indent, i.e. the column width.
pub fn compose(
    book: &FontBook,
    spec: &ParagraphSpec,
    line_width: &dyn Fn(usize) -> f64,
) -> Vec<Line> {
    let items = build_items(book, spec);
    let indent = spec.left_indent;
    let measure = |i: usize| (line_width(i) - indent).max(1.0);
    let params = Params {
        looseness: spec.looseness as i32,
        ..Params::default()
    };
    let breaks = break_lines(&items, &measure, &params);

    let mut lines = Vec::with_capacity(breaks.len());
    let mut start = 0usize;
    for (li, br) in breaks.iter().enumerate() {
        // Skip discardable items at the start of every line but the first.
        let mut s = start;
        if li > 0 {
            while s < br.position && !matches!(items[s], Item::Box { .. }) {
                s += 1;
            }
        }
        let ratio = br.ratio.clamp(-1.0, 1e6);
        let ratio = if ratio.is_finite() { ratio } else { 0.0 };
        let mut x = 0.0;
        let mut frags = Vec::new();
        for (j, it) in items.iter().enumerate().take(br.position).skip(s) {
            match it {
                Item::Box { width, content } if content.tab.is_some() => {
                    // Ragged lines re-measure tabs from the line's real start;
                    // justified lines keep the first-pass width (fixed boxes).
                    let (w, leader) = if spec.align == Align::Justify {
                        (*width, content.tab.unwrap_or(Leader::None))
                    } else {
                        tab_width(book, spec, &items, j, br.position, x, ratio)
                    };
                    if let Some(f) = leader_fragment(book, content, leader, x, x + w) {
                        frags.push(f);
                    }
                    x += w;
                }
                Item::Box { width, content } => {
                    if !content.shaped.glyphs.is_empty() {
                        frags.push(content.fragment(x));
                    }
                    x += width;
                }
                Item::Glue {
                    width,
                    stretch,
                    shrink,
                } => {
                    // The paragraph-ending fill glue (and forced-break fill) only
                    // absorbs the slack of a last line; it must not count as
                    // content, or centred/right-aligned last lines lose their shift.
                    if *stretch >= 1e8 {
                        continue;
                    }
                    let adj = if ratio >= 0.0 {
                        ratio * stretch
                    } else {
                        ratio * shrink
                    };
                    x += width + adj;
                }
                Item::Penalty { .. } => {}
            }
        }
        if let Item::Penalty {
            content: Some(p), ..
        } = &items[br.position]
        {
            frags.push(p.fragment(x));
            x += book.get(p.font).to_pt(p.shaped.advance, p.size);
        }
        let target = measure(li);
        let shift = match spec.align {
            Align::Center => ((target - x) / 2.0).max(0.0),
            Align::Right => (target - x).max(0.0),
            _ => 0.0,
        };
        for f in &mut frags {
            f.x += indent + shift;
        }
        if li == 0 {
            if let Some(m) = &spec.marker {
                let shaped = book.shape(m.font, &m.text);
                let w = book.get(m.font).to_pt(shaped.advance, spec.size);
                let gap = spec.size * 0.5;
                frags.insert(
                    0,
                    Fragment {
                        x: (indent - w - gap).max(0.0),
                        font: m.font,
                        size: spec.size,
                        shaped,
                        rise: 0.0,
                        color: m.color,
                        deco: 0,
                        tag: 0,
                    },
                );
            }
        }
        lines.push(Line {
            fragments: frags,
            width: line_width(li),
            ratio: br.ratio,
            hyphenated: br.flagged,
        });
        start = br.position + 1;
    }
    lines
}

/// Right edge of a line's ink, for tests and overflow checks.
pub fn line_extent(book: &FontBook, line: &Line) -> f64 {
    line.fragments
        .iter()
        .map(|f| f.x + book.get(f.font).to_pt(f.shaped.advance, f.size))
        .fold(0.0, f64::max)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::font::load_bundled_serif;

    const TEXT: &str = "Desktop publishing began in 1985 when Aldus released PageMaker for the \
        Macintosh. Combined with the LaserWriter and PostScript, it let ordinary offices produce \
        typeset pages that had previously required specialised equipment and trained compositors. \
        Its pasteboard metaphor, windowshade handles and automatic text flow made layout \
        approachable, and the program defined an industry for more than a decade.";

    fn spec(book_font: FontId, align: Align, hyphenate: bool) -> ParagraphSpec {
        ParagraphSpec {
            runs: vec![TextRun::new(TEXT, book_font)],
            size: 10.0,
            align,
            first_line_indent: 15.0,
            left_indent: 0.0,
            hyphenate,
            ..ParagraphSpec::default()
        }
    }

    fn en() -> Option<(hypher::Lang, usize, usize)> {
        lang::hyphenation("en")
    }

    #[test]
    fn syllable_rules() {
        assert_eq!(syllables("cat", en()), vec!["cat"]);
        let s = syllables("hyphenation", en());
        assert!(s.len() > 1);
        assert_eq!(s.concat(), "hyphenation");
        assert!(s[0].chars().count() >= HYPHEN_LEFT_MIN);
        assert!(s.last().unwrap().chars().count() >= HYPHEN_RIGHT_MIN);
        assert_eq!(syllables("x1234567", en()), vec!["x1234567"]);
        assert_eq!(syllables("hyphenation", None), vec!["hyphenation"]);
    }

    #[test]
    fn hyphenation_follows_the_language() {
        let de = lang::hyphenation("de-DE");
        let s = syllables("Silbentrennung", de);
        assert!(s.len() >= 3, "{s:?}");
        assert_eq!(s.concat(), "Silbentrennung");
        assert_eq!(s, ["Sil", "ben", "tren", "nung"]);
        for (tag, word) in [
            ("fr", "anticonstitutionnellement"),
            ("es", "extraordinariamente"),
            ("it", "precipitevolissimevolmente"),
            ("nl", "hottentottententoonstelling"),
            ("ru", "достопримечательность"),
            ("pl", "konstantynopolitańczykowianeczka"),
            ("el", "ανεξαρτησία"),
            ("tr", "çekoslovakyalılaştıramadıklarımızdanmışsınız"),
        ] {
            let s = syllables(word, lang::hyphenation(tag));
            assert!(s.len() > 2, "{tag}: {s:?}");
            assert_eq!(s.concat(), word);
        }
        // Long Cyrillic words (> 45 bytes) must not panic.
        let long = "превысокомногорассмотрительствующийпревысокомногорассмотрительствующий";
        assert!(syllables(long, lang::hyphenation("ru")).len() > 2);
    }

    #[test]
    fn paragraph_language_reaches_the_composer() {
        let mut b = FontBook::default();
        let fam = load_bundled_serif(&mut b).unwrap();
        let text = "Donaudampfschifffahrtsgesellschaftskapitän Silbentrennungsalgorithmus \
                    Rechtsschutzversicherungsgesellschaften Nahrungsmittelunverträglichkeit";
        let mut s = ParagraphSpec {
            runs: vec![TextRun::new(text, fam.regular)],
            align: Align::Justify,
            hyphenate: true,
            language: "de".into(),
            ..ParagraphSpec::default()
        };
        let de = compose(&b, &s, &|_| 110.0);
        assert!(de.iter().any(|l| l.hyphenated));
        // An unsupported language is simply not hyphenated.
        s.language = "ja".into();
        let ja = compose(&b, &s, &|_| 110.0);
        assert!(ja.iter().all(|l| !l.hyphenated));
    }

    #[test]
    fn tracking_changes_widths_and_breaks() {
        let mut b = FontBook::default();
        let fam = load_bundled_serif(&mut b).unwrap();
        let mut s = spec(fam.regular, Align::Left, false);
        let plain = compose(&b, &s, &|_| 200.0);
        for r in &mut s.runs {
            r.tracking = 100.0;
        }
        let wide = compose(&b, &s, &|_| 200.0);
        assert!(
            wide.len() > plain.len(),
            "{} vs {}",
            wide.len(),
            plain.len()
        );
        for l in &wide {
            assert!(line_extent(&b, l) <= 200.0 + 0.01);
        }
        // The renderer sees tracking in the glyph advances (font units).
        let g = &wide[0].fragments[0].shaped.glyphs[0];
        assert!(g.x_advance > b.get(fam.regular).glyph_advance(g.id) as i32);
    }

    #[test]
    fn no_break_spaces_hold_words_together() {
        let mut b = FontBook::default();
        let fam = load_bundled_serif(&mut b).unwrap();
        let text = "aaaa 10\u{a0}mm bbbb 20\u{a0}kg cccc 30\u{202f}% dddd 40\u{a0}cm eeee";
        let s = ParagraphSpec {
            runs: vec![TextRun::new(text, fam.regular)],
            ..ParagraphSpec::default()
        };
        for w in [40.0, 55.0, 70.0] {
            for l in compose(&b, &s, &|_| w) {
                for f in &l.fragments {
                    let t = &f.shaped.text;
                    assert!(t != "10" && t != "mm" && t != "%", "split at {w}: {t:?}");
                    // No .notdef boxes for missing no-break-space glyphs.
                    assert!(f.shaped.glyphs.iter().all(|g| g.id != 0), "{t:?}");
                }
            }
        }
    }

    #[test]
    fn small_caps_fallback_without_smcp() {
        let mut b = FontBook::default();
        let fam = load_bundled_serif(&mut b).unwrap();
        let mut t = TextRun::new("Small Caps", fam.regular);
        t.set_small_caps(&b);
        if b.get(fam.regular).has_feature(b"smcp") {
            assert!(t.features.contains(Features::SMALL_CAPS));
            assert_eq!(t.text, "Small Caps");
        } else {
            assert_eq!(t.text, "SMALL CAPS");
            assert!((t.scale - 0.8).abs() < 1e-9);
        }
    }

    #[test]
    fn spec_hash_covers_new_fields() {
        let h = |s: &ParagraphSpec| {
            let mut x = std::collections::hash_map::DefaultHasher::new();
            s.hash(&mut x);
            x.finish()
        };
        let base = spec(FontId(0), Align::Left, true);
        let mut a = base.clone();
        a.language = "de".into();
        let mut t = base.clone();
        t.tabs.push(TabStop::left(50.0));
        let mut r = base.clone();
        r.runs[0].tracking = 10.0;
        let mut f = base.clone();
        f.runs[0].features = Features::OLDSTYLE_FIGURES;
        let all = [h(&base), h(&a), h(&t), h(&r), h(&f)];
        for i in 0..all.len() {
            for j in i + 1..all.len() {
                assert_ne!(all[i], all[j]);
            }
        }
        assert_eq!(h(&base), h(&base.clone()));
    }

    fn tab_spec(fam: FontId, text: &str, tabs: Vec<TabStop>) -> ParagraphSpec {
        ParagraphSpec {
            runs: vec![TextRun::new(text, fam)],
            tabs,
            ..ParagraphSpec::default()
        }
    }

    fn frag<'a>(l: &'a Line, text: &str) -> &'a Fragment {
        l.fragments
            .iter()
            .find(|f| f.shaped.text == text)
            .unwrap_or_else(|| panic!("no fragment {text:?} in {:?}", texts(l)))
    }

    fn texts(l: &Line) -> Vec<String> {
        l.fragments.iter().map(|f| f.shaped.text.clone()).collect()
    }

    fn right_edge(b: &FontBook, f: &Fragment) -> f64 {
        f.x + b.get(f.font).to_pt(f.shaped.advance, f.size)
    }

    #[test]
    fn default_tab_stops_every_half_inch() {
        let mut b = FontBook::default();
        let fam = load_bundled_serif(&mut b).unwrap();
        let lines = compose(&b, &tab_spec(fam.regular, "a\tb\tc", vec![]), &|_| 300.0);
        assert_eq!(lines.len(), 1);
        assert!((frag(&lines[0], "b").x - 36.0).abs() < 1e-6);
        assert!((frag(&lines[0], "c").x - 72.0).abs() < 1e-6);
        // Stops are measured from the column edge, not the indent.
        let mut s = tab_spec(fam.regular, "a\tb", vec![]);
        s.left_indent = 10.0;
        let l = compose(&b, &s, &|_| 300.0);
        assert!((frag(&l[0], "b").x - 36.0).abs() < 1e-6);
    }

    #[test]
    fn left_center_right_and_decimal_tabs() {
        let mut b = FontBook::default();
        let fam = load_bundled_serif(&mut b).unwrap();
        let stops = vec![
            TabStop::left(60.0),
            TabStop {
                position: 120.0,
                align: TabAlign::Center,
                leader: Leader::None,
            },
            TabStop {
                position: 200.0,
                align: TabAlign::Decimal('.'),
                leader: Leader::None,
            },
            TabStop {
                position: 280.0,
                align: TabAlign::Right,
                leader: Leader::None,
            },
        ];
        let l = compose(
            &b,
            &tab_spec(fam.regular, "x\tleft\tmid\t12.50\tend", stops),
            &|_| 300.0,
        );
        assert_eq!(l.len(), 1);
        let line = &l[0];
        assert!((frag(line, "left").x - 60.0).abs() < 1e-6);
        let mid = frag(line, "mid");
        assert!(((mid.x + right_edge(&b, mid)) / 2.0 - 120.0).abs() < 1e-6);
        let num = frag(line, "12.50");
        let font = b.get(num.font);
        let before: i32 = num.shaped.glyphs[..2].iter().map(|g| g.x_advance).sum();
        assert!((num.x + font.to_pt(before, num.size) - 200.0).abs() < 1e-6);
        assert!((right_edge(&b, frag(line, "end")) - 280.0).abs() < 1e-6);
    }

    #[test]
    fn toc_line_with_dot_leaders() {
        let mut b = FontBook::default();
        let fam = load_bundled_serif(&mut b).unwrap();
        let right = |leader| TabStop {
            position: 250.0,
            align: TabAlign::Right,
            leader,
        };
        let entries = ["Introduction\t1", "A much longer chapter title\t127"];
        let mut dot_starts = Vec::new();
        for e in entries {
            let l = compose(
                &b,
                &tab_spec(fam.regular, e, vec![right(Leader::Dots)]),
                &|_| 250.0,
            );
            assert_eq!(l.len(), 1);
            let line = &l[0];
            let page = line.fragments.last().unwrap();
            assert!(
                (right_edge(&b, page) - 250.0).abs() < 1e-6,
                "{:?}",
                texts(line)
            );
            let dots = line
                .fragments
                .iter()
                .find(|f| f.shaped.text.starts_with("...."))
                .expect("dot leader");
            // Leaders stay clear of the title and the number.
            let title_end = right_edge(&b, &line.fragments[line.fragments.len() - 3]);
            assert!(dots.x > title_end);
            assert!(right_edge(&b, dots) < page.x);
            assert_eq!(dots.shaped.glyphs.len(), dots.shaped.text.len());
            dot_starts.push(dots.x);
        }
        // Dots sit on a common grid, so leaders on neighbouring lines line up.
        let pitch = {
            let l = compose(
                &b,
                &tab_spec(fam.regular, entries[0], vec![right(Leader::Dots)]),
                &|_| 250.0,
            );
            let d = l[0]
                .fragments
                .iter()
                .find(|f| f.shaped.text.starts_with(".."))
                .unwrap();
            b.get(d.font).to_pt(d.shaped.glyphs[0].x_advance, d.size)
        };
        let k = (dot_starts[0] - dot_starts[1]) / pitch;
        assert!((k - k.round()).abs() < 0.01, "{dot_starts:?} pitch {pitch}");
        // Underline and dash leaders.
        let l = compose(
            &b,
            &tab_spec(fam.regular, "Name\t", vec![right(Leader::Underline)]),
            &|_| 250.0,
        );
        let u = l[0].fragments.last().unwrap();
        assert_eq!(u.deco, UNDERLINE);
        assert!((right_edge(&b, u) - 250.0).abs() < 1e-6);
        let l = compose(
            &b,
            &tab_spec(fam.regular, "a\tb", vec![right(Leader::Dashes)]),
            &|_| 250.0,
        );
        assert!(l[0]
            .fragments
            .iter()
            .any(|f| f.shaped.text.starts_with("---")));
    }

    #[test]
    fn wrapped_text_before_a_tab_still_aligns() {
        let mut b = FontBook::default();
        let fam = load_bundled_serif(&mut b).unwrap();
        let stop = TabStop {
            position: 150.0,
            align: TabAlign::Right,
            leader: Leader::Dots,
        };
        let text = "A very long chapter title that will not fit on one line\t42";
        let lines = compose(&b, &tab_spec(fam.regular, text, vec![stop]), &|_| 150.0);
        assert!(lines.len() >= 2);
        let last = lines.last().unwrap();
        let n = frag(last, "42");
        assert!(
            (right_edge(&b, n) - 150.0).abs() < 1e-6,
            "{:?}",
            texts(last)
        );
        for l in &lines {
            assert!(line_extent(&b, l) <= 150.0 + 0.01);
        }
    }

    #[test]
    fn tabs_in_justified_lines_are_fixed_boxes() {
        let mut b = FontBook::default();
        let fam = load_bundled_serif(&mut b).unwrap();
        let mut s = tab_spec(
            fam.regular,
            "1.\tJustified text with a hanging number set with a tab and enough words to wrap \
             onto several lines of the column.",
            vec![TabStop::left(20.0)],
        );
        s.align = Align::Justify;
        let lines = compose(&b, &s, &|_| 160.0);
        assert!(lines.len() >= 3);
        assert!((frag(&lines[0], "Justified").x - 20.0).abs() < 1e-6);
        for l in &lines[..lines.len() - 1] {
            assert!((line_extent(&b, l) - 160.0).abs() < 0.01);
        }
    }

    #[test]
    fn spaces_next_to_tabs_are_absorbed_and_tabs_span_runs() {
        let mut b = FontBook::default();
        let fam = load_bundled_serif(&mut b).unwrap();
        let s = ParagraphSpec {
            runs: vec![
                TextRun::new("Title ", fam.regular),
                TextRun::new("\t ", fam.italic),
                TextRun::new("9", fam.regular),
            ],
            tabs: vec![TabStop::left(100.0)],
            ..ParagraphSpec::default()
        };
        let l = compose(&b, &s, &|_| 200.0);
        assert!((frag(&l[0], "9").x - 100.0).abs() < 1e-6);
    }

    #[test]
    fn punctuation_split() {
        assert_eq!(split_punct("(hello),"), ("(", "hello", "),"));
        assert_eq!(split_punct("1985"), ("1985", "", ""));
    }

    #[test]
    fn justified_lines_fill_the_measure() {
        let mut b = FontBook::default();
        let fam = load_bundled_serif(&mut b).unwrap();
        let lines = compose(&b, &spec(fam.regular, Align::Justify, true), &|_| 200.0);
        assert!(lines.len() >= 5);
        for l in &lines[..lines.len() - 1] {
            let e = line_extent(&b, l);
            assert!((e - 200.0).abs() < 0.01, "line ends at {e}");
        }
        // Last line is set at natural width.
        assert!(line_extent(&b, lines.last().unwrap()) < 200.0);
    }

    #[test]
    fn ragged_lines_never_overflow() {
        let mut b = FontBook::default();
        let fam = load_bundled_serif(&mut b).unwrap();
        for align in [Align::Left, Align::Center, Align::Right] {
            let lines = compose(&b, &spec(fam.regular, align, false), &|_| 180.0);
            for l in &lines {
                assert!(line_extent(&b, l) <= 180.0 + 0.01);
            }
        }
    }

    #[test]
    fn all_text_survives() {
        let mut b = FontBook::default();
        let fam = load_bundled_serif(&mut b).unwrap();
        let lines = compose(&b, &spec(fam.regular, Align::Justify, true), &|_| 120.0);
        let mut out = String::new();
        for l in &lines {
            for f in &l.fragments {
                out.push_str(&f.shaped.text);
            }
        }
        let squash = |s: &str| {
            s.chars()
                .filter(|c| !c.is_whitespace() && *c != '-')
                .collect::<String>()
        };
        assert_eq!(squash(&out), squash(TEXT));
    }

    #[test]
    fn marker_hangs_in_indent() {
        let mut b = FontBook::default();
        let fam = load_bundled_serif(&mut b).unwrap();
        let mut s = spec(fam.regular, Align::Left, false);
        s.left_indent = 20.0;
        s.first_line_indent = 0.0;
        s.marker = Some(TextRun::new("•", fam.regular));
        let lines = compose(&b, &s, &|_| 200.0);
        let first = &lines[0].fragments;
        assert_eq!(first[0].shaped.text, "•");
        assert!(first[0].x < 20.0);
        assert!((first[1].x - 20.0).abs() < 1e-9);
    }

    #[test]
    fn centred_ornament_is_centred() {
        let mut b = FontBook::default();
        let fam = load_bundled_serif(&mut b).unwrap();
        let mut s = spec(fam.regular, Align::Center, false);
        s.runs = vec![TextRun::new("*\u{2003}*\u{2003}*", fam.regular)];
        s.first_line_indent = 0.0;
        let lines = compose(&b, &s, &|_| 300.0);
        let xs: Vec<f64> = lines[0].fragments.iter().map(|f| f.x).collect();
        assert!(xs[0] > 100.0, "{xs:?}");
    }
}
