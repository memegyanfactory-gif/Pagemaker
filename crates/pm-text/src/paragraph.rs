//! Turn styled text into composed lines: shaping → items → Knuth–Plass → set lines.

use std::sync::Arc;

use crate::compose::{break_lines, finish, Item, Params, FORCE_BREAK, NO_BREAK};
use crate::font::{FontBook, FontId, Shaped};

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
        }
    }
}

/// Everything the composer needs to set one paragraph.
#[derive(Debug, Clone, PartialEq)]
pub struct ParagraphSpec {
    pub runs: Vec<TextRun>,
    pub size: f64,
    pub align: Align,
    pub first_line_indent: f64,
    pub left_indent: f64,
    pub hyphenate: bool,
    /// Bullet or number hung in the left indent (lists).
    pub marker: Option<TextRun>,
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
const HYPHEN_LEFT_MIN: usize = 2;
const HYPHEN_RIGHT_MIN: usize = 3;
const HYPHEN_PENALTY: f64 = 50.0;

/// Split a word into syllables at allowed hyphenation points (English for now; TYPO-04).
fn syllables(word: &str) -> Vec<&str> {
    let letters = word.chars().count();
    if letters < MIN_WORD_FOR_HYPHENATION || !word.chars().all(char::is_alphabetic) {
        return vec![word];
    }
    let parts: Vec<&str> = hypher::hyphenate(word, hypher::Lang::English).collect();
    // Enforce minimum fragment lengths at both ends by merging edge syllables.
    let mut out: Vec<&str> = Vec::new();
    let mut start = 0;
    let mut acc = 0;
    for p in parts {
        let n = p.chars().count();
        let consumed_after = acc + n;
        let remaining = letters - consumed_after;
        let left_ok = consumed_after >= HYPHEN_LEFT_MIN;
        let right_ok = remaining >= HYPHEN_RIGHT_MIN;
        acc = consumed_after;
        if left_ok && right_ok {
            let end = word
                .char_indices()
                .nth(acc)
                .map(|(i, _)| i)
                .unwrap_or(word.len());
            out.push(&word[start..end]);
            start = end;
        }
    }
    out.push(&word[start..]);
    out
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
    // Whether whitespace separates the next word from the previous one.
    let mut space_pending = false;
    for run in &spec.runs {
        let font = book.get(run.font);
        let size = spec.size * run.scale;
        let space = font.to_pt(book.shape(run.font, " ").advance, size);
        let hyphen = book.shape(run.font, "-");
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
        };
        if run.text.starts_with(char::is_whitespace) && !run.text.starts_with('\n') {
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
            for word in segment.split_whitespace() {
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
                let sy = if spec.hyphenate {
                    syllables(core)
                } else {
                    vec![core]
                };
                if sy.len() <= 1 {
                    let shaped = book.shape(run.font, word);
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
                    let shaped = book.shape(run.font, &text);
                    items.push(Item::Box {
                        width: pt(&shaped),
                        content: piece(shaped),
                    });
                }
            }
            space_pending = segment.ends_with(char::is_whitespace);
        }
    }
    finish(&mut items);
    items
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
    let breaks = break_lines(&items, &measure, &Params::default());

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
        for it in &items[s..br.position] {
            match it {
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
                    // The final fill glue never appears before the break position, so
                    // applying the ratio is safe here.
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
            marker: None,
        }
    }

    #[test]
    fn syllable_rules() {
        assert_eq!(syllables("cat"), vec!["cat"]);
        let s = syllables("hyphenation");
        assert!(s.len() > 1);
        assert_eq!(s.concat(), "hyphenation");
        assert!(s[0].chars().count() >= HYPHEN_LEFT_MIN);
        assert!(s.last().unwrap().chars().count() >= HYPHEN_RIGHT_MIN);
        assert_eq!(syllables("x1234567"), vec!["x1234567"]);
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
}
