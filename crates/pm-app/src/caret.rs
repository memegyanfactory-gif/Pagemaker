//! On-canvas caret (UI-06): where each character of a block sits on the
//! laid-out pages, built by matching the drawn glyph runs back to the block's
//! text (hyphens added at line ends, small-caps case changes, drop caps and
//! note numbers are allowed for). Used to draw the caret and selection on the
//! page, to turn clicks into text offsets, and to move by visual lines.

use pm_layout::{LayoutResult, Rect};
use pm_model::doc::BlockId;
use pm_text::font::FontBook;

/// A caret position: byte `offset` in the block text, drawn at `x` on the
/// line whose baseline is `y` (page points), with the line's type `size`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stop {
    pub offset: usize,
    pub page: usize,
    pub x: f64,
    pub y: f64,
    pub size: f64,
}

#[derive(Debug, Clone, Default)]
pub struct CaretMap {
    pub block: Option<BlockId>,
    pub stops: Vec<Stop>,
    pub len: usize,
}

fn inside(r: &Rect, x: f64, y: f64) -> bool {
    x >= r.x - 2.0 && x <= r.x + r.w + 2.0 && y >= r.y - 2.0 && y <= r.y + r.h + 2.0
}

fn same(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

impl CaretMap {
    pub fn build(layout: &LayoutResult, book: &FontBook, block: BlockId, text: &str) -> CaretMap {
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let mut runs: Vec<(usize, &pm_layout::GlyphRun, bool)> = Vec::new();
        let mut areas: Vec<(usize, Rect)> = Vec::new();
        for p in &layout.pages {
            for a in p.blocks.iter().filter(|a| a.block == block) {
                areas.push((p.index, a.rect));
                for g in &p.runs {
                    if inside(&a.rect, g.x + 0.5, g.y - g.size * 0.3)
                        && !runs.iter().any(|(_, r, _)| std::ptr::eq(*r, g))
                    {
                        runs.push((p.index, g, false));
                    }
                }
            }
        }
        // Reading order: by page and line; a drop cap (a much larger run on a
        // later line) comes first in its block.
        let base = runs.iter().map(|(_, g, _)| g.size).fold(f64::MAX, f64::min);
        for r in &mut runs {
            r.2 = r.1.size > base * 1.8 && r.1.shaped.text.chars().count() <= 2;
        }
        runs.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then(b.2.cmp(&a.2))
                .then(a.1.y.total_cmp(&b.1.y))
                .then(a.1.x.total_cmp(&b.1.x))
        });
        let mut stops = Vec::new();
        let mut pos = 0usize; // index into chars
        for (page, g, cap) in runs {
            let rt: Vec<(usize, char)> = g.shaped.text.char_indices().collect();
            if rt.is_empty() {
                continue;
            }
            // Skip spaces (and soft hyphens) in the text before this run.
            let mut p = pos;
            while p < chars.len() && (chars[p].1.is_whitespace() || chars[p].1 == '\u{ad}') {
                p += 1;
            }
            if p >= chars.len() || !same(rt[0].1, chars[p].1) {
                continue; // note number, leader dots, list marker…
            }
            let font = book.get(g.font);
            let x_at = |byte: usize| -> f64 {
                let units: i32 = g
                    .shaped
                    .glyphs
                    .iter()
                    .filter(|gl| (gl.cluster as usize) < byte)
                    .map(|gl| gl.x_advance)
                    .sum();
                g.x + font.to_pt(units, g.size)
            };
            let size = if cap { base } else { g.size };
            let y = g.y;
            let mut matched = 0;
            for (j, &(rb, rc)) in rt.iter().enumerate() {
                if p + matched >= chars.len() {
                    break;
                }
                let (tb, tc) = chars[p + matched];
                if !same(rc, tc) {
                    // A hyphen added at the line end is not in the text.
                    let _ = j;
                    break;
                }
                stops.push(Stop {
                    offset: tb,
                    page,
                    x: x_at(rb),
                    y,
                    size,
                });
                matched += 1;
            }
            if matched == 0 {
                continue;
            }
            let end_byte = rt.get(matched).map_or(g.shaped.text.len(), |c| c.0);
            let end_off = chars.get(p + matched).map_or(text.len(), |c| c.0);
            if !cap {
                stops.push(Stop {
                    offset: end_off,
                    page,
                    x: x_at(end_byte),
                    y,
                    size,
                });
            }
            pos = p + matched;
        }
        // An empty block still takes a caret at its start.
        if stops.is_empty() {
            if let Some(&(page, r)) = areas.first() {
                let size = 10.0;
                stops.push(Stop {
                    offset: 0,
                    page,
                    x: r.x,
                    y: r.y + size,
                    size,
                });
            }
        }
        CaretMap {
            block: Some(block),
            stops,
            len: text.len(),
        }
    }

    /// Where to draw the caret for `offset`: the stop at the offset, or the
    /// nearest one before it (offsets inside spaces sit after the word).
    pub fn at(&self, offset: usize) -> Option<Stop> {
        self.stops
            .iter()
            .filter(|s| s.offset <= offset)
            .max_by_key(|s| s.offset)
            .copied()
            .or_else(|| self.stops.first().copied())
    }

    /// The offset nearest to a point on `page`: the closest line, then x.
    pub fn nearest(&self, page: usize, x: f64, y: f64) -> Option<usize> {
        let on: Vec<&Stop> = self.stops.iter().filter(|s| s.page == page).collect();
        let pool = if on.is_empty() {
            self.stops.iter().collect()
        } else {
            on
        };
        let line_y = pool.iter().map(|s| s.y).min_by(|a, b| {
            let da = if y > *a { y - a - 2.0 } else { a - y - 2.0 }.abs();
            let db = if y > *b { y - b - 2.0 } else { b - y - 2.0 }.abs();
            da.total_cmp(&db)
        })?;
        pool.iter()
            .filter(|s| (s.y - line_y).abs() < 0.5)
            .min_by(|a, b| (a.x - x).abs().total_cmp(&(b.x - x).abs()))
            .map(|s| s.offset)
    }

    /// The offset one visual line up (`dir` < 0) or down, keeping x.
    pub fn vertical(&self, offset: usize, dir: i32) -> usize {
        let Some(cur) = self.at(offset) else {
            return offset;
        };
        let mut lines: Vec<(usize, f64)> = Vec::new();
        for s in &self.stops {
            if !lines
                .iter()
                .any(|l| l.0 == s.page && (l.1 - s.y).abs() < 0.5)
            {
                lines.push((s.page, s.y));
            }
        }
        lines.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let Some(i) = lines
            .iter()
            .position(|l| l.0 == cur.page && (l.1 - cur.y).abs() < 0.5)
        else {
            return offset;
        };
        let j = i as i64 + dir.signum() as i64;
        if j < 0 {
            return 0;
        }
        let Some(&(page, y)) = lines.get(j as usize) else {
            return self.len;
        };
        self.stops
            .iter()
            .filter(|s| s.page == page && (s.y - y).abs() < 0.5)
            .min_by(|a, b| (a.x - cur.x).abs().total_cmp(&(b.x - cur.x).abs()))
            .map_or(offset, |s| s.offset)
    }

    /// Start (`end` = false) or end of the visual line holding `offset`.
    pub fn line_edge(&self, offset: usize, end: bool) -> usize {
        let Some(cur) = self.at(offset) else {
            return offset;
        };
        let on_line = self
            .stops
            .iter()
            .filter(|s| s.page == cur.page && (s.y - cur.y).abs() < 0.5);
        if end {
            on_line.map(|s| s.offset).max().unwrap_or(offset)
        } else {
            on_line.map(|s| s.offset).min().unwrap_or(offset)
        }
    }

    /// Highlight rectangles (page, rect) for the selection `a..b`, one per line.
    pub fn selection_rects(&self, a: usize, b: usize) -> Vec<(usize, Rect)> {
        let (a, b) = (a.min(b), a.max(b));
        let mut out: Vec<(usize, Rect)> = Vec::new();
        for s in self.stops.iter().filter(|s| s.offset >= a && s.offset <= b) {
            let top = s.y - s.size * 0.8;
            let h = s.size * 1.05;
            match out
                .iter_mut()
                .find(|(p, r)| *p == s.page && (r.y - top).abs() < 0.5)
            {
                Some((_, r)) => {
                    let x0 = r.x.min(s.x);
                    let x1 = (r.x + r.w).max(s.x);
                    r.x = x0;
                    r.w = x1 - x0;
                }
                None => out.push((
                    s.page,
                    Rect {
                        x: s.x,
                        y: top,
                        w: 0.0,
                        h,
                    },
                )),
            }
        }
        out.retain(|(_, r)| r.w > 0.1);
        out
    }

    /// The word around `offset` (for double-click).
    pub fn word_at(text: &str, offset: usize) -> (usize, usize) {
        let is_w = |c: char| c.is_alphanumeric() || c == '\'' || c == '\u{2019}' || c == '-';
        let mut a = offset.min(text.len());
        while a > 0 {
            let Some(c) = text[..a].chars().next_back() else {
                break;
            };
            if !is_w(c) {
                break;
            }
            a -= c.len_utf8();
        }
        let mut b = offset.min(text.len());
        while let Some(c) = text[b..].chars().next() {
            if !is_w(c) {
                break;
            }
            b += c.len_utf8();
        }
        (a, b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_layout::{layout, FlowOptions, LayoutCache};
    use pm_model::doc::{Document, Role, Run, StyleSheet};
    use pm_model::page::{find_preset, PageSetup};
    use pm_model::units::Pt;

    fn setup() -> (Document, BlockId, FontBook, LayoutResult) {
        let mut d = Document::new(
            PageSetup::for_preset(&find_preset("A6").unwrap()),
            StyleSheet::book(Pt(10.0)),
        );
        let s = d.add_story();
        d.push_block(s, Role::Heading(1), vec![Run::plain("Title")]);
        let text = "The quick brown fox jumps over the lazy dog and keeps running far beyond the hills into extraordinarily unfamiliar countryside.";
        let id = d.push_block(s, Role::Paragraph, vec![Run::plain(text)]);
        d.assign_ids();
        let mut book = FontBook::default();
        let fonts = pm_text::font::load_bundled(&mut book).unwrap();
        let r = layout(
            &d,
            &book,
            &fonts,
            &mut LayoutCache::default(),
            &FlowOptions::default(),
        );
        (d, id, book, r)
    }

    #[test]
    fn every_offset_has_a_place_and_clicks_round_trip() {
        let (d, id, book, r) = setup();
        let text = d.block(id).unwrap().text();
        let m = CaretMap::build(&r, &book, id, &text);
        // Every word start is a stop.
        for (i, _) in text.match_indices(' ') {
            assert!(
                m.stops.iter().any(|s| s.offset == i + 1),
                "offset {}",
                i + 1
            );
        }
        assert!(m.stops.iter().any(|s| s.offset == text.len()));
        // Clicking at a stop gives its offset back.
        for s in m.stops.iter().step_by(7) {
            let o = m.nearest(s.page, s.x + 0.1, s.y - 2.0).unwrap();
            let back = m.at(o).unwrap();
            assert!((back.x - s.x).abs() < 3.0 && (back.y - s.y).abs() < 0.5);
        }
        // Several lines, and moving down then up returns near the start.
        let lines: std::collections::BTreeSet<i64> =
            m.stops.iter().map(|s| (s.y * 10.0) as i64).collect();
        assert!(lines.len() >= 3);
        let down = m.vertical(4, 1);
        assert!(m.at(down).unwrap().y > m.at(4).unwrap().y);
        let up = m.vertical(down, -1);
        assert!((m.at(up).unwrap().y - m.at(4).unwrap().y).abs() < 0.5);
        assert!(m.line_edge(4, true) > 4);
        assert_eq!(m.line_edge(4, false), 0);
        assert_eq!(m.selection_rects(0, 9).len(), 1);
        assert!(m.selection_rects(0, text.len()).len() >= 3);
        assert_eq!(CaretMap::word_at(&text, 6), (4, 9));
    }
}
