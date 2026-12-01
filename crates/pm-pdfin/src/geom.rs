//! Geometry (IMP-14): glyphs → words → lines, column detection from an x-coverage
//! histogram (whitespace rivers), lines → blocks, and first-pass reading order
//! (bands split by full-width blocks; inside a band, column by column, top to bottom).

use crate::interp::{FontInfo, PageContent, RawGlyph};

/// Text direction class. Non-horizontal text is kept but laid out line by line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    /// Left to right (normal).
    H,
    /// Top to bottom (rotated 90° clockwise).
    Down,
    /// Bottom to top (rotated 90° counter-clockwise).
    Up,
    /// Upside down.
    Flip,
}

impl Dir {
    fn of(d: (f32, f32)) -> Dir {
        if d.0.abs() >= d.1.abs() {
            if d.0 >= 0.0 {
                Dir::H
            } else {
                Dir::Flip
            }
        } else if d.1 > 0.0 {
            Dir::Down
        } else {
            Dir::Up
        }
    }

    /// Page point → (u along the text, v across it, growing "down" the text).
    fn uv(self, x: f32, y: f32) -> (f32, f32) {
        match self {
            Dir::H => (x, y),
            Dir::Down => (y, -x),
            Dir::Up => (-y, x),
            Dir::Flip => (-x, -y),
        }
    }
}

/// A word (or a style-uniform piece of one) on a line.
#[derive(Debug, Clone)]
pub struct Word {
    pub text: String,
    /// Page bbox: x0, y0, x1, y1.
    pub bb: [f32; 4],
    pub u0: f32,
    pub u1: f32,
    /// Baseline, across the text direction.
    pub v: f32,
    pub size: f32,
    pub font: u32,
    pub bold: bool,
    pub italic: bool,
    pub mono: bool,
    pub color: [u8; 3],
    pub mcid: Option<i32>,
    pub artifact: bool,
    pub rise: f32,
    /// Separated from the previous word on the line by white space.
    pub space_before: bool,
    /// Raised and smaller than the line's main text.
    pub sup: bool,
}

#[derive(Debug, Clone)]
pub struct Line {
    pub words: Vec<Word>,
    pub bb: [f32; 4],
    pub dir: Dir,
    /// Baseline (v) of the line's main text.
    pub v: f32,
    pub u0: f32,
    /// Dominant font size (character-weighted).
    pub size: f32,
    /// Column index, `None` when the line crosses a gutter (spans columns).
    pub col: Option<usize>,
}

impl Line {
    pub fn text(&self) -> String {
        let mut s = String::new();
        for w in &self.words {
            if w.space_before && !s.is_empty() {
                s.push(' ');
            }
            s.push_str(&w.text);
        }
        s
    }

    pub fn chars(&self) -> usize {
        self.words.iter().map(|w| w.text.chars().count()).sum()
    }

    /// Share of characters in bold.
    pub fn bold_share(&self) -> f32 {
        share(&self.words, |w| w.bold)
    }

    pub fn italic_share(&self) -> f32 {
        share(&self.words, |w| w.italic)
    }

    pub fn mono_share(&self) -> f32 {
        share(&self.words, |w| w.mono)
    }

    /// The main font (most characters).
    pub fn main_font(&self) -> u32 {
        let mut counts: Vec<(u32, usize)> = Vec::new();
        for w in &self.words {
            let n = w.text.chars().count();
            match counts.iter_mut().find(|(f, _)| *f == w.font) {
                Some(c) => c.1 += n,
                None => counts.push((w.font, n)),
            }
        }
        counts
            .into_iter()
            .max_by_key(|c| c.1)
            .map(|c| c.0)
            .unwrap_or(0)
    }

    fn height(&self) -> f32 {
        self.bb[3] - self.bb[1]
    }
}

fn share(words: &[Word], f: impl Fn(&Word) -> bool) -> f32 {
    let total: usize = words.iter().map(|w| w.text.chars().count()).sum();
    if total == 0 {
        return 0.0;
    }
    let n: usize = words
        .iter()
        .filter(|w| f(w))
        .map(|w| w.text.chars().count())
        .sum();
    n as f32 / total as f32
}

/// What a layout block holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Content {
    Text,
    /// Index into the page's images.
    Image(usize),
}

#[derive(Debug, Clone)]
pub struct GBlock {
    pub lines: Vec<Line>,
    pub bb: [f32; 4],
    pub content: Content,
    pub col: Option<usize>,
}

impl GBlock {
    pub fn size(&self) -> f32 {
        weighted_size(&self.lines)
    }
}

/// Character-weighted dominant size of some lines.
pub fn weighted_size(lines: &[Line]) -> f32 {
    let mut hist: Vec<(f32, usize)> = Vec::new();
    for w in lines.iter().flat_map(|l| l.words.iter()) {
        if w.sup {
            continue;
        }
        let s = (w.size * 2.0).round() / 2.0;
        let n = w.text.chars().count();
        match hist.iter_mut().find(|(k, _)| *k == s) {
            Some(e) => e.1 += n,
            None => hist.push((s, n)),
        }
    }
    hist.into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(a.0.total_cmp(&b.0)))
        .map(|e| e.0)
        .unwrap_or_else(|| lines.first().map(|l| l.size).unwrap_or(10.0))
}

fn union(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}

/// Glyph quad bounding box in page space.
fn glyph_bb(g: &RawGlyph) -> [f32; 4] {
    let (dx, dy) = g.dir;
    // "Up" on a y-down page, perpendicular to the direction.
    let (ux, uy) = (dy, -dx);
    let asc = 0.75 * g.size;
    let desc = 0.25 * g.size;
    let pts = [
        (g.x + ux * asc, g.y + uy * asc),
        (g.x - ux * desc, g.y - uy * desc),
        (g.x + dx * g.adv + ux * asc, g.y + dy * g.adv + uy * asc),
        (g.x + dx * g.adv - ux * desc, g.y + dy * g.adv - uy * desc),
    ];
    let mut bb = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for (x, y) in pts {
        bb[0] = bb[0].min(x);
        bb[1] = bb[1].min(y);
        bb[2] = bb[2].max(x);
        bb[3] = bb[3].max(y);
    }
    bb
}

struct G<'g> {
    g: &'g RawGlyph,
    dir: Dir,
    u: f32,
    v: f32,
}

/// Build lines from a page's glyphs. Lines are not yet split at gutters; call
/// [`split_lines`] once columns are known.
pub fn raw_lines(content: &PageContent<'_>, fonts: &[FontInfo]) -> Vec<(Dir, Vec<Word>)> {
    let mut gs: Vec<G<'_>> = Vec::with_capacity(content.glyphs.len());
    for g in &content.glyphs {
        if g.size <= 0.01 || g.size > 2000.0 {
            continue;
        }
        let dir = Dir::of(g.dir);
        let (u, v) = dir.uv(g.x, g.y);
        gs.push(G { g, dir, u, v });
    }
    // Drop exact overprints (fake bold, shadows): same text at nearly the same spot.
    dedupe(&mut gs);

    let mut out = Vec::new();
    for dir in [Dir::H, Dir::Down, Dir::Up, Dir::Flip] {
        let mut d: Vec<&G<'_>> = gs.iter().filter(|g| g.dir == dir).collect();
        if d.is_empty() {
            continue;
        }
        d.sort_by(|a, b| a.v.total_cmp(&b.v));
        // Cluster by baseline. The tolerance follows the larger glyph but is capped
        // so a drop cap does not swallow its neighbours.
        // Each cluster keeps the size-weighted mean of its baselines, so a
        // glyph in another column cannot drag the reference down and chain two
        // separate lines together (lines 10 pt apart at 7 pt stay apart).
        let mut clusters: Vec<(f32, f32, f32, Vec<&G<'_>>)> = Vec::new();
        for g in d {
            let s = g.g.size;
            let joined = match clusters.last_mut() {
                Some((sum_v, sum_w, sref, members)) => {
                    // Follow the smaller glyph: a superscript (≈0.6 em, raised
                    // ≈0.35 em) still joins, but a big title in the next column
                    // cannot chain two body lines together.
                    let vref = *sum_v / *sum_w;
                    let small = sref.min(s);
                    let tol = 0.6 * small;
                    if (g.v - vref).abs() <= tol {
                        // Superscripts and drop caps barely move the mean.
                        let w = s * s;
                        *sum_v += g.v * w;
                        *sum_w += w;
                        *sref = sref.max(s);
                        members.push(g);
                        true
                    } else {
                        false
                    }
                }
                None => false,
            };
            if !joined {
                clusters.push((g.v * s * s, s * s, s, vec![g]));
            }
        }
        // Re-attach clusters made only of small raised note marks ("8", "*")
        // to the line they touch: they are raised further than the baseline
        // tolerance and would otherwise become one-character paragraphs.
        let is_mark = |c: &(f32, f32, f32, Vec<&G<'_>>)| {
            c.3.len() <= 3
                && c.3.iter().all(|g| {
                    let t = g.g.text.trim();
                    !t.is_empty() && t.chars().all(|ch| ch.is_ascii_digit() || "*†‡§".contains(ch))
                })
        };
        let mut i = 0;
        while i < clusters.len() {
            if !is_mark(&clusters[i]) {
                i += 1;
                continue;
            }
            let (mv, ms) = (clusters[i].0 / clusters[i].1, clusters[i].2);
            let (mu0, mu1) = clusters[i]
                .3
                .iter()
                .fold((f32::MAX, f32::MIN), |(a, b), g| (a.min(g.u), b.max(g.u + g.g.adv)));
            let target = clusters
                .iter()
                .enumerate()
                .filter(|(j, c)| {
                    *j != i
                        && c.2 > ms * 1.15
                        && (c.0 / c.1 - mv).abs() <= 0.5 * c.2
                        && c.3.iter().any(|g| {
                            let end = g.u + g.g.adv;
                            (mu0 - end).abs() <= 1.0 * c.2 || (g.u - mu1).abs() <= 1.0 * c.2
                        })
                })
                .min_by(|a, b| (a.1 .0 / a.1 .1 - mv).abs().total_cmp(&(b.1 .0 / b.1 .1 - mv).abs()))
                .map(|(j, _)| j);
            if let Some(j) = target {
                let moved = std::mem::take(&mut clusters[i].3);
                clusters[j].3.extend(moved);
                clusters.remove(i);
            } else {
                i += 1;
            }
        }
        for (_, _, _, mut members) in clusters {
            members.sort_by(|a, b| a.u.total_cmp(&b.u));
            let words = make_words(&members, fonts);
            if !words.is_empty() {
                out.push((dir, words));
            }
        }
    }
    out
}

fn dedupe(gs: &mut Vec<G<'_>>) {
    let mut keep = vec![true; gs.len()];
    for i in 0..gs.len() {
        let a = &gs[i];
        for j in (i.saturating_sub(12))..i {
            if !keep[j] {
                continue;
            }
            let b = &gs[j];
            let tol = 0.08 * a.g.size.max(1.0);
            if a.dir == b.dir
                && a.g.text == b.g.text
                && a.g.text != " "
                && (a.u - b.u).abs() < tol
                && (a.v - b.v).abs() < tol
            {
                keep[i] = false;
                break;
            }
        }
    }
    let mut k = keep.into_iter();
    gs.retain(|_| k.next().unwrap_or(true));
}

fn make_words(members: &[&G<'_>], fonts: &[FontInfo]) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    let mut pending_space = false;
    let mut last_end: Option<f32> = None;
    for g in members {
        let raw = g.g;
        if raw.text == " " {
            pending_space = true;
            last_end = Some(last_end.map_or(g.u + raw.adv, |e: f32| e.max(g.u + raw.adv)));
            continue;
        }
        let bb = glyph_bb(raw);
        let fi = fonts.get(raw.font as usize);
        let bold = fi.is_some_and(|f| f.bold);
        let italic = fi.is_some_and(|f| f.italic);
        let mono = fi.is_some_and(|f| f.mono);
        let gap = last_end.map(|e| g.u - e);
        let space = pending_space || gap.is_some_and(|gap| gap > 0.15 * raw.size);
        let style_break = words.last().is_some_and(|w| {
            let rel = (w.size - raw.size).abs() / w.size.max(raw.size);
            rel > 0.12
                || (w.rise - raw.rise).abs() > 0.1 * raw.size
                || w.bold != bold
                || w.italic != italic
        });
        match words.last_mut() {
            Some(w) if !space && !style_break && last_end.is_some() => {
                w.text.push_str(&raw.text);
                w.bb = union(w.bb, bb);
                w.u1 = w.u1.max(g.u + raw.adv);
            }
            _ => words.push(Word {
                text: raw.text.clone(),
                bb,
                u0: g.u,
                u1: g.u + raw.adv,
                v: g.v,
                size: raw.size,
                font: raw.font,
                bold,
                italic,
                mono,
                color: raw.color,
                mcid: raw.mcid,
                artifact: raw.artifact,
                rise: raw.rise,
                space_before: space,
                sup: false,
            }),
        }
        pending_space = false;
        last_end = Some(last_end.map_or(g.u + raw.adv, |e| e.max(g.u + raw.adv)));
    }
    words
}

/// Split baseline clusters into lines at large gaps and at gutters.
pub fn split_lines(clusters: Vec<(Dir, Vec<Word>)>, gutters: &[(f32, f32)]) -> Vec<Line> {
    let mut lines = Vec::new();
    for (dir, words) in clusters {
        let mut cur: Vec<Word> = Vec::new();
        for w in words {
            if let Some(prev) = cur.last() {
                let gap = w.u0 - prev.u1;
                let s = prev.size.max(w.size);
                let crosses = dir == Dir::H
                    && gutters.iter().any(|&(g0, g1)| {
                        let lo = prev.bb[2].max(g0);
                        let hi = w.bb[0].min(g1);
                        hi - lo >= 0.5 * (g1 - g0).min(6.0)
                    });
                // A footnote mark hanging just past the measure of a justified
                // line belongs to that line, even though it pokes into the gutter.
                let note_mark = gap < 0.6 * s
                    && w.size < 0.85 * prev.size
                    && w.text.chars().all(|c| c.is_ascii_digit() || "*†‡§".contains(c))
                    && w.text.chars().count() <= 3;
                if (crosses && !note_mark) || gap > 2.5 * s {
                    lines.push(finish_line(std::mem::take(&mut cur), dir));
                }
            }
            cur.push(w);
        }
        if !cur.is_empty() {
            lines.push(finish_line(cur, dir));
        }
    }
    attach_note_marks(lines)
}

/// A line that is only a small raised note mark ("8", "*") is folded into the
/// line it touches; justified text can push the mark into the gutter, where it
/// lands in a neighbouring column's baseline cluster.
fn attach_note_marks(mut lines: Vec<Line>) -> Vec<Line> {
    let is_mark = |l: &Line| {
        l.words.len() == 1 && {
            let t = l.words[0].text.trim();
            !t.is_empty()
                && t.chars().count() <= 3
                && t.chars().all(|c| c.is_ascii_digit() || "*†‡§".contains(c))
        }
    };
    let mut i = 0;
    while i < lines.len() {
        if !is_mark(&lines[i]) {
            i += 1;
            continue;
        }
        let m = &lines[i];
        let (mx0, mv, ms, mdir) = (m.bb[0], m.v, m.size, m.dir);
        let target = lines
            .iter()
            .enumerate()
            .filter(|(j, l)| {
                *j != i
                    && l.dir == mdir
                    && l.size > ms * 1.15
                    && (l.v - mv).abs() <= 0.6 * l.size
                    && mx0 >= l.bb[0] - 1.0 * l.size
                    && mx0 <= l.bb[2] + 1.0 * l.size
            })
            .min_by(|a, b| (a.1.v - mv).abs().total_cmp(&(b.1.v - mv).abs()))
            .map(|(j, _)| j);
        match target {
            Some(j) => {
                let mut w = lines.remove(i).words.remove(0);
                w.space_before = false;
                let j = if j > i { j - 1 } else { j };
                let words = std::mem::take(&mut lines[j].words);
                let dir = lines[j].dir;
                let mut words = words;
                let at = words.iter().position(|x| x.bb[0] > w.bb[0]).unwrap_or(words.len());
                words.insert(at, w);
                let col = lines[j].col;
                let mut l = finish_line(words, dir);
                l.col = col;
                lines[j] = l;
            }
            None => i += 1,
        }
    }
    lines
}

fn finish_line(mut words: Vec<Word>, dir: Dir) -> Line {
    if let Some(w) = words.first_mut() {
        w.space_before = false;
    }
    let mut bb = words[0].bb;
    for w in &words {
        bb = union(bb, w.bb);
    }
    // Main size and baseline: character-weighted over the largest common size.
    let mut best: Option<(f32, usize, f32)> = None;
    {
        let mut hist: Vec<(f32, usize, f32)> = Vec::new();
        for w in &words {
            let s = (w.size * 2.0).round() / 2.0;
            let n = w.text.chars().count();
            match hist.iter_mut().find(|(k, _, _)| *k == s) {
                Some(e) => e.1 += n,
                None => hist.push((s, n, w.v)),
            }
        }
        for h in hist {
            if best.is_none_or(|b| h.1 > b.1) {
                best = Some(h);
            }
        }
    }
    let (size, _, v) = best.unwrap_or((words[0].size, 0, words[0].v));
    for w in &mut words {
        w.sup = w.size < 0.85 * size && (w.v < v - 0.15 * size || w.rise > 0.05 * size);
    }
    let u0 = words.iter().map(|w| w.u0).fold(f32::MAX, f32::min);
    Line {
        words,
        bb,
        dir,
        v,
        u0,
        size,
        col: None,
    }
}

/// Find column gutters from an x-coverage histogram of horizontal text in the
/// body band (IMP-14). Returns gutter intervals (x0, x1), left to right.
/// The gutter set most pages share (positions rounded to 2 pt), with the page
/// width it was found on; `None` when fewer than two pages agree.
pub fn common_gutters(pages: &[(&[(f32, f32)], f32)]) -> Option<(Vec<(f32, f32)>, f32)> {
    // Two gutter sets agree when they have the same count and every gutter's
    // centre is within 6 pt (gutter edges move with the text beside them).
    let same = |a: &[(f32, f32)], b: &[(f32, f32)]| {
        a.len() == b.len()
            && a.iter()
                .zip(b)
                .all(|(x, y)| ((x.0 + x.1) / 2.0 - (y.0 + y.1) / 2.0).abs() <= 6.0)
    };
    let mut best: Option<(usize, usize)> = None;
    for (i, (g, _)) in pages.iter().enumerate() {
        if g.is_empty() {
            continue;
        }
        let n = pages.iter().filter(|(h, _)| same(g, h)).count();
        // Prefer more agreement, then more columns.
        if best.is_none_or(|(bn, bi)| n > bn || (n == bn && g.len() > pages[bi].0.len())) {
            best = Some((n, i));
        }
    }
    let (n, i) = best?;
    (n >= 2).then(|| (pages[i].0.to_vec(), pages[i].1))
}

/// True when no word in the page body overlaps the interior of any gutter.
pub fn gutters_fit(lines: &[Line], page_h: f32, gutters: &[(f32, f32)]) -> bool {
    lines
        .iter()
        .filter(|l| l.dir == Dir::H && l.bb[1] > page_h * 0.08 && l.bb[3] < page_h * 0.92)
        .flat_map(|l| l.words.iter())
        .all(|w| {
            gutters
                .iter()
                .all(|&(g0, g1)| {
                    // Only the middle half of the gutter must be free: its
                    // edges move with each page's line endings.
                    let q = (g1 - g0) / 4.0;
                    w.bb[2] <= g0 + q || w.bb[0] >= g1 - q
                })
        })
}

pub fn find_gutters(lines: &[Line], page_h: f32) -> Vec<(f32, f32)> {
    let body: Vec<&Line> = lines
        .iter()
        .filter(|l| {
            l.dir == Dir::H && l.bb[1] > page_h * 0.08 && l.bb[3] < page_h * 0.92 && l.chars() > 1
        })
        .collect();
    if body.len() < 6 {
        return Vec::new();
    }
    let x0 = body
        .iter()
        .map(|l| l.bb[0])
        .fold(f32::MAX, f32::min)
        .floor();
    let x1 = body.iter().map(|l| l.bb[2]).fold(f32::MIN, f32::max).ceil();
    let width = x1 - x0;
    if !(width > 50.0 && width < 20_000.0) {
        return Vec::new();
    }
    let n = width as usize + 1;
    let mut cov = vec![0u32; n];
    // Fragments: split lines at word gaps over one em so loose justified lines
    // and gutters are told apart by coverage, not by a single gap.
    let mut frags: Vec<(f32, f32, f32, f32)> = Vec::new();
    for l in &body {
        let mut start = l.words[0].bb[0];
        let mut end = l.words[0].bb[2];
        for w in &l.words[1..] {
            if w.bb[0] - end > 1.0 * l.size {
                frags.push((start, end, l.bb[1], l.bb[3]));
                start = w.bb[0];
            }
            end = end.max(w.bb[2]);
        }
        frags.push((start, end, l.bb[1], l.bb[3]));
    }
    for &(a, b, _, _) in &frags {
        let i0 = ((a - x0).max(0.0)) as usize;
        let i1 = ((b - x0).max(0.0) as usize).min(n - 1);
        for c in &mut cov[i0..=i1.max(i0)] {
            *c += 1;
        }
    }
    let max = *cov.iter().max().unwrap_or(&0);
    if max < 4 {
        return Vec::new();
    }
    let low = (max as f32 * 0.08).floor() as u32;
    let median_size = {
        let mut s: Vec<f32> = body.iter().map(|l| l.size).collect();
        s.sort_by(|a, b| a.total_cmp(b));
        s[s.len() / 2]
    };
    let min_gap = (0.6 * median_size).max(4.0);
    let mut gutters = Vec::new();
    let mut i = 0;
    while i < n {
        if cov[i] <= low {
            let start = i;
            while i < n && cov[i] <= low {
                i += 1;
            }
            let end = i; // exclusive
            let gx0 = x0 + start as f32;
            let gx1 = x0 + end as f32;
            if start == 0 || end >= n || gx1 - gx0 < min_gap {
                continue;
            }
            // Substantial text on both sides, wide enough to be columns.
            let left: Vec<_> = frags.iter().filter(|f| f.1 <= gx0 + 0.5).collect();
            let right: Vec<_> = frags.iter().filter(|f| f.0 >= gx1 - 0.5).collect();
            let lmax = cov[..start].iter().copied().max().unwrap_or(0);
            let rmax = cov[end..].iter().copied().max().unwrap_or(0);
            let lw = gx0 - x0;
            let rw = x1 - gx1;
            if left.len() < 3
                || right.len() < 3
                || lmax < max * 3 / 10
                || rmax < max * 3 / 10
                || lw < 0.15 * width
                || rw < 0.15 * width
            {
                continue;
            }
            // The text next to the gutter must overlap vertically.
            let near_l: Vec<_> = left
                .iter()
                .filter(|f| gx0 - f.1 < 2.0 * median_size)
                .collect();
            let near_r: Vec<_> = right
                .iter()
                .filter(|f| f.0 - gx1 < 2.0 * median_size)
                .collect();
            if near_l.len() < 3 || near_r.len() < 3 {
                continue;
            }
            let span = |v: &[&&(f32, f32, f32, f32)]| {
                (
                    v.iter().map(|f| f.2).fold(f32::MAX, f32::min),
                    v.iter().map(|f| f.3).fold(f32::MIN, f32::max),
                )
            };
            let (la, lb) = span(&near_l);
            let (ra, rb) = span(&near_r);
            let ov = lb.min(rb) - la.max(ra);
            if ov < 0.3 * (lb - la).min(rb - ra) {
                continue;
            }
            gutters.push((gx0, gx1));
        } else {
            i += 1;
        }
    }
    gutters
}

/// Assign each horizontal line a column (or `None` when it crosses a gutter).
pub fn assign_columns(lines: &mut [Line], gutters: &[(f32, f32)]) {
    for l in lines.iter_mut() {
        l.col = column_of(l.bb, gutters);
    }
}

pub fn column_of(bb: [f32; 4], gutters: &[(f32, f32)]) -> Option<usize> {
    if gutters.is_empty() {
        return Some(0);
    }
    let mut col = 0;
    for &(g0, g1) in gutters {
        let mid = (g0 + g1) / 2.0;
        if bb[2] <= mid + (g1 - g0) * 0.25 {
            break;
        }
        if bb[0] < mid - (g1 - g0) * 0.25 {
            return None;
        }
        col += 1;
    }
    Some(col)
}

/// A line opening with a bare number of up to three digits followed by text.
fn starts_with_number(l: &Line) -> bool {
    l.words.len() > 1 && {
        let t = l.words[0].text.trim_end_matches(['.', ')']);
        !t.is_empty() && t.len() <= 3 && t.chars().all(|c| c.is_ascii_digit())
    }
}

fn starts_with_marker(l: &Line) -> bool {
    let t = l.text();
    crate::rules::list_marker(&t).is_some()
}

/// Group lines of one column/band into blocks (top to bottom).
fn group(mut lines: Vec<Line>) -> Vec<GBlock> {
    lines.sort_by(|a, b| a.v.total_cmp(&b.v).then(a.u0.total_cmp(&b.u0)));
    let mut blocks: Vec<GBlock> = Vec::new();
    let mut cur: Vec<Line> = Vec::new();
    for l in lines {
        if l.dir != Dir::H {
            // Rotated text: one block per line, kept in place.
            blocks.push(GBlock {
                bb: l.bb,
                col: l.col,
                lines: vec![l],
                content: Content::Text,
            });
            continue;
        }
        if !cur.is_empty() && !joins(&cur, &l) {
            blocks.push(make_block(std::mem::take(&mut cur)));
        }
        cur.push(l);
    }
    if !cur.is_empty() {
        blocks.push(make_block(cur));
    }
    blocks
}

fn make_block(lines: Vec<Line>) -> GBlock {
    let mut bb = lines[0].bb;
    for l in &lines {
        bb = union(bb, l.bb);
    }
    GBlock {
        col: lines[0].col,
        bb,
        lines,
        content: Content::Text,
    }
}

/// Does line `l` continue the block made of `cur`?
fn joins(cur: &[Line], l: &Line) -> bool {
    let p = cur.last().expect("non-empty");
    let s = p.size.max(l.size);
    let gap = l.v - p.v;
    if gap <= 0.2 * s {
        // Same baseline (separate fragment) or out of order: separate block.
        return false;
    }
    if (p.size - l.size).abs() > 0.12 * s {
        return false;
    }
    if gap > 1.6 * s {
        return false;
    }
    if cur.len() >= 2 {
        let mut pitches: Vec<f32> = cur.windows(2).map(|w| w[1].v - w[0].v).collect();
        pitches.sort_by(|a, b| a.total_cmp(b));
        let pitch = pitches[pitches.len() / 2];
        if gap > pitch * 1.25 + 0.5 {
            return false;
        }
    }
    // Vertical white space above the line (beyond ordinary leading).
    let clear = l.bb[1] - p.bb[3];
    if clear > 0.9 * s {
        return false;
    }
    // Horizontal overlap with the block.
    let bx0 = cur.iter().map(|l| l.bb[0]).fold(f32::MAX, f32::min);
    let bx1 = cur.iter().map(|l| l.bb[2]).fold(f32::MIN, f32::max);
    if l.bb[2] < bx0 || l.bb[0] > bx1 {
        return false;
    }
    // Style changes: a whole bold (or monospaced) line next to a plain one.
    let pb = p.bold_share() > 0.9;
    let lb = l.bold_share() > 0.9;
    if pb != lb && (cur.iter().all(|x| x.bold_share() > 0.9) || lb) {
        return false;
    }
    // A one-line, wholly italic heading ("Cover and Evidence") above roman text:
    // short, no closing punctuation, next line not italic.
    if cur.len() == 1
        && p.italic_share() > 0.9
        && l.italic_share() < 0.5
        && !ends_sentence(&p.text())
        && !p.text().trim_end().ends_with([',', ';', ':', '-'])
        && p.text().split_whitespace().count() <= 12
    {
        return false;
    }
    let pm = p.mono_share() > 0.9;
    if pm != (l.mono_share() > 0.9) {
        return false;
    }
    if pm {
        // Code: indentation is part of the content.
        return true;
    }
    // A list marker always starts a new block.
    if starts_with_marker(l) {
        return false;
    }
    // So does a superscript mark at the start of a line (the next footnote).
    if l.words.len() > 1 && l.words[0].sup {
        return false;
    }
    // Stacked notes: a block that began with a bare number ("1 Text…") ends
    // where the next line begins with a bare number ("2 Text…").
    if starts_with_number(&cur[0]) && starts_with_number(l) {
        return false;
    }
    let first = &cur[0];
    let tol = 0.5 * s;
    if cur.len() == 1 {
        // Second line: flush with the first, or the first was indented (paragraph
        // indent), or a hanging indent after a list marker.
        if (l.bb[0] - first.bb[0]).abs() <= tol || l.bb[0] < first.bb[0] {
            return true;
        }
        if starts_with_marker(first) && first.words.len() > 1 {
            let text_x = first.words[1].bb[0];
            return (l.bb[0] - text_x).abs() <= tol * 2.0;
        }
        return false;
    }
    let body_left = cur[1..].iter().map(|x| x.bb[0]).fold(f32::MAX, f32::min);
    if l.bb[0] > body_left + tol || l.bb[0] < body_left - tol {
        // Indented new paragraph, or text back at the margin after a hanging indent.
        return centred(cur, l);
    }
    // Justified block whose previous line ended short with a full stop: new paragraph.
    if cur.len() >= 3 {
        let rights: Vec<f32> = cur[..cur.len() - 1].iter().map(|x| x.bb[2]).collect();
        let rmax = rights.iter().copied().fold(f32::MIN, f32::max);
        let rmin = rights.iter().copied().fold(f32::MAX, f32::min);
        let justified = rmax - rmin < 1.0;
        let width = rmax - body_left;
        if justified && p.bb[2] < rmax - (0.15 * width).max(3.0 * s) && ends_sentence(&p.text()) {
            return false;
        }
    }
    true
}

/// Centred text: lines share a centre rather than a left edge.
fn centred(cur: &[Line], l: &Line) -> bool {
    let c = |x: &Line| (x.bb[0] + x.bb[2]) / 2.0;
    let lc = c(l);
    cur.iter().all(|x| (c(x) - lc).abs() < 0.5 * l.size)
        && cur.iter().any(|x| (x.bb[0] - l.bb[0]).abs() > 0.5 * l.size)
}

pub fn ends_sentence(t: &str) -> bool {
    let t = t.trim_end_matches(['"', '\'', '\u{201D}', '\u{2019}', ')', ']', '*']);
    t.ends_with(['.', '!', '?', ':', ';', '\u{2026}'])
}

/// Group lines into blocks and order them: the page is cut into horizontal bands
/// by blocks that span columns; inside a band, columns are read left to right,
/// each top to bottom.
pub fn blocks_in_order(
    lines: Vec<Line>,
    images: &[[f32; 4]],
    gutters: &[(f32, f32)],
) -> Vec<GBlock> {
    let ncols = gutters.len() + 1;
    let (spanning, columnar): (Vec<Line>, Vec<Line>) =
        lines.into_iter().partition(|l| l.col.is_none());
    let mut span_blocks = group(spanning);
    // Images are blocks of their own.
    let mut image_blocks: Vec<GBlock> = Vec::new();
    for (i, bb) in images.iter().enumerate() {
        let b = [bb[0], bb[1], bb[0] + bb[2], bb[1] + bb[3]];
        let col = column_of(b, gutters);
        let g = GBlock {
            lines: Vec::new(),
            bb: b,
            content: Content::Image(i),
            col,
        };
        if col.is_none() {
            span_blocks.push(g);
        } else {
            image_blocks.push(g);
        }
    }
    span_blocks.sort_by(|a, b| a.bb[1].total_cmp(&b.bb[1]));
    if ncols == 1 && span_blocks.iter().all(|b| b.content != Content::Text) {
        // Single column: one flow, images placed by their top edge.
        let mut blocks = group(columnar);
        blocks.extend(image_blocks);
        blocks.extend(span_blocks);
        blocks.sort_by(|a, b| a.bb[1].total_cmp(&b.bb[1]));
        return blocks;
    }
    // Band boundaries: the vertical middle of each spanning block.
    let cuts: Vec<f32> = span_blocks
        .iter()
        .map(|b| (b.bb[1] + b.bb[3]) / 2.0)
        .collect();
    let band_of = |y: f32| cuts.iter().filter(|&&c| y > c).count();
    let nb = cuts.len() + 1;
    let mut per: Vec<Vec<Vec<Line>>> = vec![vec![Vec::new(); ncols]; nb];
    for l in columnar {
        let c = l.col.unwrap_or(0).min(ncols - 1);
        let b = band_of(l.v);
        per[b][c].push(l);
    }
    let mut img_per: Vec<Vec<Vec<GBlock>>> = vec![vec![Vec::new(); ncols]; nb];
    for g in image_blocks {
        let c = g.col.unwrap_or(0).min(ncols - 1);
        let b = band_of((g.bb[1] + g.bb[3]) / 2.0);
        img_per[b][c].push(g);
    }
    let mut out = Vec::new();
    let mut spans = span_blocks.into_iter();
    for (band, cols) in per.into_iter().enumerate() {
        if band > 0 {
            if let Some(s) = spans.next() {
                out.push(s);
            }
        }
        for (c, ls) in cols.into_iter().enumerate() {
            let mut bs = group(ls);
            bs.append(&mut img_per[band][c]);
            bs.sort_by(|a, b| a.bb[1].total_cmp(&b.bb[1]));
            out.extend(bs);
        }
    }
    out.extend(spans);
    out
}

/// Lines in the top/bottom band of the page, candidates for running heads/feet.
pub fn in_band(l: &Line, page_h: f32) -> Option<bool> {
    let band = page_h * 0.08;
    if l.bb[3] <= band + l.height() * 0.5 && l.bb[1] < band {
        Some(true)
    } else if l.bb[1] >= page_h - band - l.height() * 0.5 && l.bb[3] > page_h - band {
        Some(false)
    } else {
        None
    }
}
