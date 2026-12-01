//! Ruled-table detection for born-digital PDFs (IMP-34, MVP part).
//!
//! A table is a stack of at least three horizontal rules with the same left
//! and right edges (booktabs style: top rule, rule under the header, rules or
//! space between rows, bottom rule). Rows are the bands between consecutive
//! rules; columns are the x-ranges that are empty in every row. Text lines
//! inside the region are taken out of the normal flow and become cells.

use crate::geom::{Line, Word};
use pm_model::doc::{Run, Table, TableCell, TableRow};

/// A detected table: its box (x0, y0, x1, y1) and content.
#[derive(Debug, Clone)]
pub struct Found {
    pub bb: [f32; 4],
    pub table: Table,
    pub col: Option<usize>,
}

/// Horizontal rules: (x0, x1, y, thickness).
fn horizontal(rules: &[[f32; 4]]) -> Vec<(f32, f32, f32, f32)> {
    let mut v: Vec<(f32, f32, f32, f32)> = rules
        .iter()
        .filter(|r| r[3] <= 2.5 && r[2] >= 30.0)
        .map(|r| (r[0], r[0] + r[2], r[1] + r[3] / 2.0, r[3]))
        .collect();
    v.sort_by(|a, b| a.2.total_cmp(&b.2));
    v
}

/// Group rules that share both edges (within 3 pt) and stack closely.
fn stacks(h: &[(f32, f32, f32, f32)], max_gap: f32) -> Vec<Vec<(f32, f32, f32, f32)>> {
    let mut out: Vec<Vec<(f32, f32, f32, f32)>> = Vec::new();
    let mut used = vec![false; h.len()];
    for i in 0..h.len() {
        if used[i] {
            continue;
        }
        used[i] = true;
        let mut s = vec![h[i]];
        for j in i + 1..h.len() {
            if used[j] {
                continue;
            }
            let last = *s.last().expect("non-empty");
            if (h[j].0 - last.0).abs() <= 3.0
                && (h[j].1 - last.1).abs() <= 3.0
                && h[j].2 - last.2 <= max_gap
                && h[j].2 - last.2 > 1.0
            {
                used[j] = true;
                s.push(h[j]);
            }
        }
        if s.len() >= 3 {
            out.push(s);
        }
    }
    out
}

/// Find ruled tables among `lines`; returns the tables and the lines that
/// remain in the normal flow.
pub fn detect(lines: Vec<Line>, rules: &[[f32; 4]], body: f32) -> (Vec<Found>, Vec<Line>) {
    let h = horizontal(rules);
    if h.len() < 3 {
        return (Vec::new(), lines);
    }
    let mut found = Vec::new();
    let mut rest = lines;
    for s in stacks(&h, body.max(6.0) * 8.0) {
        let (x0, x1) = (s[0].0, s[0].1);
        let (y0, y1) = (s[0].2, s.last().expect("non-empty").2);
        let inside = |l: &Line| {
            let cx = (l.bb[0] + l.bb[2]) / 2.0;
            let cy = (l.bb[1] + l.bb[3]) / 2.0;
            cx >= x0 - 1.0 && cx <= x1 + 1.0 && cy > y0 && cy < y1
        };
        let (tl, others): (Vec<Line>, Vec<Line>) = rest.into_iter().partition(|l| inside(l));
        rest = others;
        // Rows: bands between consecutive rules that contain text.
        let mut rows: Vec<(Vec<&Line>, f32)> = Vec::new();
        for w in s.windows(2) {
            let (top, bottom) = (w[0].2, w[1].2);
            let band: Vec<&Line> = tl
                .iter()
                .filter(|l| {
                    let cy = (l.bb[1] + l.bb[3]) / 2.0;
                    cy > top && cy < bottom
                })
                .collect();
            if !band.is_empty() {
                rows.push((band, w[1].3));
            }
        }
        if rows.len() < 2 {
            rest.extend(tl);
            continue;
        }
        // Columns: x ranges covered by no word in any row.
        let words: Vec<&Word> = tl.iter().flat_map(|l| l.words.iter()).collect();
        let mut spans: Vec<(f32, f32)> = words.iter().map(|w| (w.bb[0], w.bb[2])).collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let gap_min = (body * 0.8).max(4.0);
        let mut cols: Vec<(f32, f32)> = Vec::new();
        for (a, b) in spans {
            match cols.last_mut() {
                Some(c) if a <= c.1 + gap_min => c.1 = c.1.max(b),
                _ => cols.push((a, b)),
            }
        }
        if cols.len() < 2 {
            rest.extend(tl);
            continue;
        }
        let col_of = |w: &Word| {
            let cx = (w.bb[0] + w.bb[2]) / 2.0;
            cols.iter()
                .position(|c| cx >= c.0 - 0.5 && cx <= c.1 + 0.5)
                .unwrap_or(0)
        };
        let heavy = rows.iter().map(|r| r.1).fold(0.0, f32::max);
        let mut trows = Vec::with_capacity(rows.len());
        for (k, (band, under)) in rows.iter().enumerate() {
            let mut cells: Vec<Vec<&Word>> = vec![Vec::new(); cols.len()];
            let mut ls: Vec<&&Line> = band.iter().collect();
            ls.sort_by(|a, b| a.v.total_cmp(&b.v));
            for l in ls {
                for w in &l.words {
                    cells[col_of(w)].push(w);
                }
            }
            let bold = cells.iter().flatten().filter(|w| w.bold).count() * 2
                > cells.iter().flatten().count();
            let header =
                k == 0 && (bold || (*under > 0.3 && *under >= heavy * 0.6 && rows.len() > 2));
            trows.push(TableRow {
                cells: cells
                    .into_iter()
                    .map(|ws| {
                        let text = ws
                            .iter()
                            .map(|w| w.text.as_str())
                            .collect::<Vec<_>>()
                            .join(" ");
                        TableCell::runs(vec![Run::plain(text)])
                    })
                    .collect(),
                header,
            });
        }
        let total: f32 = cols.iter().map(|c| c.1 - c.0).sum();
        let col_widths = cols.iter().map(|c| (c.1 - c.0) / total.max(1.0)).collect();
        let col = tl.first().and_then(|l| l.col);
        found.push(Found {
            bb: [x0, y0, x1, y1],
            table: Table {
                rows: trows,
                col_widths,
            },
            col,
        });
    }
    (found, rest)
}
