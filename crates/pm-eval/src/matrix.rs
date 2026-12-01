//! Page-size matrix (TEST-06): a document laid out with the Book template at
//! eight page sizes must have no overset, keep every glyph run on the page,
//! never overlap two text lines, and lose no text.

use std::collections::{BTreeMap, HashMap};

use pm_layout::{GlyphRun, LayoutResult, PageLayout, Rect};
use pm_model::doc::Document;
use pm_model::page::{find_preset, PageSetup};
use pm_model::templates;

use crate::corpus::par_map;
use crate::emit::pdf::{fonts, lay_out};

/// The eight sizes of TEST-06 (names as in `page-presets.tsv`).
pub const SIZES: [&str; 8] = [
    "A3",
    "A4",
    "A5",
    "Letter",
    "6 × 9 in",
    "5 × 8 in",
    "4 × 5 in",
    "4 × 4 in",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ProblemKind {
    /// Text did not fit (`overset_lines` > 0 or an overset frame).
    Overset,
    /// A glyph run (body, folio or running head) crosses the trim box.
    OffPage,
    /// Two text runs in one frame overlap.
    Overlap,
    /// A body run is in no text frame.
    OutsideFrames,
    /// Letters of the document missing from the layout.
    LostText,
    /// Layout panicked.
    Panic,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    pub kind: ProblemKind,
    pub size: &'static str,
    pub page: usize,
    pub detail: String,
}

/// `doc` with the Book template applied at a preset size.
pub fn at_size(doc: &Document, size: &str) -> Document {
    let base = PageSetup::for_preset(&find_preset(size).expect("preset exists"));
    let (setup, styles) = templates::apply("Book", &base);
    let mut d = doc.clone();
    d.setup = setup;
    d.styles = styles;
    d
}

struct Bx {
    x0: f64,
    x1: f64,
    y0: f64,
    y1: f64,
    text: String,
}

fn run_box(g: &GlyphRun) -> Bx {
    let (book, _) = fonts();
    let f = book.get(g.font);
    let adv = f.to_pt(g.shaped.advance, g.size);
    // Ink-ish box: about cap height above the baseline and a light descender
    // below, so solid-set lines (leading = size) do not count as overlapping.
    Bx {
        x0: g.x,
        x1: g.x + adv,
        y0: g.y - 0.72 * g.size,
        // A drop cap (one large capital) has no descender to speak of.
        y1: if g.size > 24.0
            && g.shaped.text.chars().count() <= 2
            && g.shaped.text.chars().all(|c| !c.is_lowercase())
            && !g.shaped.text.contains(['J', 'Q'])
        {
            g.y + 0.5
        } else {
            g.y + 0.18 * g.size
        },
        text: g.shaped.text.clone(),
    }
}

fn in_frame(r: &Rect, g: &GlyphRun) -> bool {
    let tol = 0.5;
    g.x >= r.x - tol && g.x <= r.x + r.w + tol && g.y >= r.y - tol && g.y <= r.y + r.h + g.size
}

fn check_page(p: &PageLayout, size: &'static str, out: &mut Vec<Problem>) {
    let (book, _) = fonts();
    let tol = 0.01;
    for g in p.runs.iter().chain(p.folio.iter()) {
        let f = book.get(g.font);
        let upem = f.units_per_em as f64;
        let adv = f.to_pt(g.shaped.advance, g.size);
        let asc = f.ascender as f64 / upem * g.size;
        let desc = -(f.descender as f64) / upem * g.size;
        if g.x < -tol
            || g.x + adv > p.width + tol
            || g.y - asc < -tol
            || g.y + desc > p.height + tol
        {
            out.push(Problem {
                kind: ProblemKind::OffPage,
                size,
                page: p.index,
                detail: format!(
                    "{:?} at ({:.1}, {:.1}) width {:.1} on a {:.1} × {:.1} pt page",
                    g.shaped.text, g.x, g.y, adv, p.width, p.height
                ),
            });
        }
    }
    // Text in a frame must not overlap other text in that frame.
    let mut per_frame: Vec<Vec<Bx>> = (0..p.frames.len()).map(|_| Vec::new()).collect();
    for g in &p.runs {
        if g.shaped.text.trim().is_empty() {
            continue;
        }
        match p.frames.iter().position(|f| in_frame(&f.rect, g)) {
            Some(i) => per_frame[i].push(run_box(g)),
            None => out.push(Problem {
                kind: ProblemKind::OutsideFrames,
                size,
                page: p.index,
                detail: format!("{:?} at ({:.1}, {:.1})", g.shaped.text, g.x, g.y),
            }),
        }
    }
    for boxes in &mut per_frame {
        boxes.sort_by(|a, b| a.y0.total_cmp(&b.y0));
        for i in 0..boxes.len() {
            for j in i + 1..boxes.len() {
                let (a, b) = (&boxes[i], &boxes[j]);
                if b.y0 >= a.y1 {
                    break;
                }
                let ox = a.x1.min(b.x1) - a.x0.max(b.x0);
                let oy = a.y1.min(b.y1) - a.y0.max(b.y0);
                if ox > 0.5 && oy > 0.5 {
                    out.push(Problem {
                        kind: ProblemKind::Overlap,
                        size,
                        page: p.index,
                        detail: format!(
                            "{:?} at ({:.1}, {:.1}) overlaps {:?} at ({:.1}, {:.1})",
                            a.text,
                            a.x0,
                            a.y1 - 0.18,
                            b.text,
                            b.x0,
                            b.y1 - 0.18
                        ),
                    });
                }
            }
        }
    }
}

fn letters(s: &str, m: &mut HashMap<char, usize>) {
    for c in s.chars().filter(|c| c.is_alphabetic()) {
        for l in c.to_lowercase() {
            *m.entry(l).or_insert(0) += 1;
        }
    }
}

/// Letters of every text the layout must show (body, tables, captions, notes).
fn doc_letters(doc: &Document) -> HashMap<char, usize> {
    let mut m = HashMap::new();
    for b in doc
        .stories
        .iter()
        .flat_map(|s| s.blocks.iter())
        .chain(doc.notes.iter().flat_map(|n| n.blocks.iter()))
        .filter(|b| !b.hidden)
    {
        letters(&b.text(), &mut m);
    }
    m
}

/// Lay `doc` out at `size` and list what is wrong.
pub fn check(doc: &Document, size: &'static str) -> (LayoutResult, Vec<Problem>) {
    let d = at_size(doc, size);
    let r = lay_out(&d);
    let problems = check_layout(&d, &r, size);
    (r, problems)
}

/// The checks of [`check`] on an existing layout of `d`.
pub fn check_layout(d: &Document, r: &LayoutResult, size: &'static str) -> Vec<Problem> {
    let mut out = Vec::new();
    let frame_overset = r
        .pages
        .iter()
        .flat_map(|p| p.frames.iter())
        .any(|f| f.overset);
    if r.overset_lines > 0 || frame_overset {
        out.push(Problem {
            kind: ProblemKind::Overset,
            size,
            page: r.pages.len(),
            detail: format!("{} overset lines", r.overset_lines),
        });
    }
    for p in &r.pages {
        check_page(p, size, &mut out);
    }
    // No lost text: every letter of the document is drawn at least as often.
    let want = doc_letters(d);
    let mut have = HashMap::new();
    for g in r.pages.iter().flat_map(|p| p.runs.iter()) {
        letters(&g.shaped.text, &mut have);
    }
    let mut missing: Vec<(char, usize)> = want
        .iter()
        .filter_map(|(c, &n)| {
            let h = have.get(c).copied().unwrap_or(0);
            (h < n).then(|| (*c, n - h))
        })
        .collect();
    missing.sort();
    if !missing.is_empty() {
        out.push(Problem {
            kind: ProblemKind::LostText,
            size,
            page: 0,
            detail: format!("letters missing from the layout: {missing:?}"),
        });
    }
    out
}

/// Result of the whole matrix.
#[derive(Debug, Clone, Default)]
pub struct MatrixReport {
    pub layouts: usize,
    pub pages: usize,
    /// (document, problem)
    pub problems: Vec<(String, Problem)>,
}

impl MatrixReport {
    pub fn count(&self, kind: ProblemKind) -> usize {
        self.problems.iter().filter(|(_, p)| p.kind == kind).count()
    }

    /// Problems per kind and size, and a few examples, as text.
    pub fn summary(&self) -> String {
        let mut by: BTreeMap<(ProblemKind, &str), usize> = BTreeMap::new();
        for (_, p) in &self.problems {
            *by.entry((p.kind, p.size)).or_insert(0) += 1;
        }
        let mut s = format!(
            "{} layouts, {} pages, {} problems\n",
            self.layouts,
            self.pages,
            self.problems.len()
        );
        for ((k, size), n) in by {
            s.push_str(&format!("  {k:?} at {size}: {n}\n"));
        }
        let mut shown: HashMap<ProblemKind, usize> = HashMap::new();
        for (doc, p) in &self.problems {
            let n = shown.entry(p.kind).or_insert(0);
            if *n < 4 {
                *n += 1;
                s.push_str(&format!(
                    "  e.g. {doc} at {} page {}: {:?} {}\n",
                    p.size,
                    p.page + 1,
                    p.kind,
                    p.detail
                ));
            }
        }
        s
    }
}

/// Every document × every size, in parallel.
pub fn run(docs: &[(String, Document)]) -> MatrixReport {
    let jobs: Vec<(usize, &'static str)> = (0..docs.len())
        .flat_map(|i| SIZES.iter().map(move |&s| (i, s)))
        .collect();
    let results = par_map(&jobs, |&(i, size)| {
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(&docs[i].1, size)));
        match r {
            Ok((r, problems)) => (i, r.pages.len(), problems),
            Err(e) => {
                let msg = e
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| e.downcast_ref::<String>().cloned())
                    .unwrap_or_default();
                let p = Problem {
                    kind: ProblemKind::Panic,
                    size,
                    page: 0,
                    detail: msg,
                };
                (i, 0, vec![p])
            }
        }
    });
    let mut rep = MatrixReport::default();
    for (i, pages, problems) in results {
        rep.layouts += 1;
        rep.pages += pages;
        rep.problems
            .extend(problems.into_iter().map(|p| (docs[i].0.clone(), p)));
    }
    rep
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::truth::{generate, Features, Spec};
    use pm_model::doc::StyleSheet;
    use pm_model::Pt;

    fn sample() -> Document {
        let mut spec = Spec::new(9, Features::all());
        spec.chapters = 1;
        let d = generate(
            &spec,
            PageSetup::for_preset(&find_preset("A5").unwrap()),
            StyleSheet::book(Pt(10.0)),
        );
        at_size(&d, "A5")
    }

    #[test]
    fn clean_layout_passes_and_damage_is_found() {
        let d = sample();
        let r = lay_out(&d);
        assert!(check_layout(&d, &r, "A5").is_empty());
        let kinds = |r: &LayoutResult| -> Vec<ProblemKind> {
            let mut k: Vec<ProblemKind> = check_layout(&d, r, "A5")
                .into_iter()
                .map(|p| p.kind)
                .collect();
            k.sort();
            k.dedup();
            k
        };
        // A line pushed onto the one below it.
        let mut bad = r.clone();
        let y0 = bad.pages[0].runs[0].y;
        let next = bad.pages[0]
            .runs
            .iter()
            .map(|g| g.y)
            .find(|&y| y > y0 + 1.0)
            .unwrap();
        for g in bad.pages[0].runs.iter_mut().filter(|g| g.y == y0) {
            g.y = next - 1.0;
        }
        assert_eq!(kinds(&bad), vec![ProblemKind::Overlap]);
        // A run past the right edge of the page.
        let mut bad = r.clone();
        let w = bad.pages[0].width;
        bad.pages[0].folio[0].x = w - 1.0;
        assert!(kinds(&bad).contains(&ProblemKind::OffPage));
        // A dropped page loses text.
        let mut bad = r.clone();
        bad.pages.pop();
        assert_eq!(kinds(&bad), vec![ProblemKind::LostText]);
        // Overset.
        let mut bad = r;
        bad.overset_lines = 3;
        assert_eq!(kinds(&bad), vec![ProblemKind::Overset]);
    }
}
