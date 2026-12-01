//! Import metrics (TEST-02): an imported document compared with its ground truth.
//!
//! Both documents are flattened into *units* (one per block; a figure with a
//! caption gives a figure unit and a caption unit). Units are matched one to one
//! by normalised text — exact matches first, then the best word-multiset Dice
//! similarity ≥ [`MIN_SIMILARITY`]; figures, which have no text, are matched in
//! order. Every structural metric is computed over that matching.

use std::collections::{HashMap, VecDeque};

use pm_model::doc::{Block, Document, NoteId, Role};

/// Minimum Dice similarity for two blocks to count as the same block.
pub const MIN_SIMILARITY: f64 = 0.6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Heading(u8),
    Para,
    Item { level: u8, ordered: bool },
    Quote,
    Caption,
    Code,
    Table { rows: usize, cols: usize },
    Figure,
}

#[derive(Debug, Clone)]
struct Unit {
    kind: Kind,
    /// Lower-case alphanumeric tokens.
    words: Vec<String>,
    notes: Vec<NoteId>,
}

/// Lower-case alphanumeric tokens (numbers included).
pub fn tokens(s: &str) -> impl Iterator<Item = String> + '_ {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_lowercase())
}

/// Tokens that contain a letter: the "words" of the text-loss metric (typed
/// list numbers, folios and note marks are not words).
pub fn words(s: &str) -> impl Iterator<Item = String> + '_ {
    tokens(s).filter(|w| w.chars().any(|c| c.is_alphabetic()))
}

fn block_notes(b: &Block, out: &mut Vec<NoteId>) {
    out.extend(b.runs.iter().filter_map(|r| r.note));
    if let Some(t) = &b.table {
        for c in t.rows.iter().flat_map(|r| r.cells.iter()) {
            for cb in &c.blocks {
                block_notes(cb, out);
            }
        }
    }
}

fn units(doc: &Document) -> Vec<Unit> {
    let mut out = Vec::new();
    for b in doc.stories.iter().flat_map(|s| s.blocks.iter()) {
        let mut notes = Vec::new();
        block_notes(b, &mut notes);
        let kind = match b.role {
            Role::Heading(l) => Kind::Heading(l),
            Role::Paragraph => Kind::Para,
            Role::ListItem { level, ordered } => Kind::Item { level, ordered },
            Role::BlockQuote => Kind::Quote,
            Role::Caption => Kind::Caption,
            Role::Code => Kind::Code,
            Role::Table => {
                let t = b.table.as_deref();
                Kind::Table {
                    rows: t.map_or(0, |t| t.rows.len()),
                    cols: t.map_or(0, |t| t.columns()),
                }
            }
            Role::Figure => {
                out.push(Unit {
                    kind: Kind::Figure,
                    words: Vec::new(),
                    notes: Vec::new(),
                });
                if b.runs.iter().all(|r| r.text.trim().is_empty()) {
                    continue;
                }
                Kind::Caption
            }
            Role::PageBreak | Role::SceneBreak => continue,
        };
        out.push(Unit {
            kind,
            words: tokens(&b.text()).collect(),
            notes,
        });
    }
    out
}

fn bag(words: &[String]) -> HashMap<&str, usize> {
    let mut m = HashMap::new();
    for w in words {
        *m.entry(w.as_str()).or_insert(0) += 1;
    }
    m
}

/// Dice coefficient of two word multisets.
fn dice(a: &HashMap<&str, usize>, na: usize, b: &HashMap<&str, usize>, nb: usize) -> f64 {
    if na + nb == 0 {
        return 0.0;
    }
    let common: usize = a
        .iter()
        .map(|(w, &n)| n.min(b.get(w).copied().unwrap_or(0)))
        .sum();
    2.0 * common as f64 / (na + nb) as f64
}

/// For each truth unit, the index of the matching got unit.
fn match_units(t: &[Unit], g: &[Unit]) -> Vec<Option<usize>> {
    let mut m: Vec<Option<usize>> = vec![None; t.len()];
    let mut used = vec![false; g.len()];
    // 1. Exact text.
    let mut by_key: HashMap<String, VecDeque<usize>> = HashMap::new();
    for (j, u) in g.iter().enumerate() {
        if !u.words.is_empty() {
            by_key.entry(u.words.join(" ")).or_default().push_back(j);
        }
    }
    for (i, u) in t.iter().enumerate() {
        if u.words.is_empty() {
            continue;
        }
        if let Some(q) = by_key.get_mut(&u.words.join(" ")) {
            if let Some(j) = q.pop_front() {
                m[i] = Some(j);
                used[j] = true;
            }
        }
    }
    // 2. Best similarity, greedy.
    let tb: Vec<HashMap<&str, usize>> = t.iter().map(|u| bag(&u.words)).collect();
    let gb: Vec<HashMap<&str, usize>> = g.iter().map(|u| bag(&u.words)).collect();
    let mut cand: Vec<(f64, usize, usize)> = Vec::new();
    for (i, u) in t.iter().enumerate() {
        if m[i].is_some() || u.words.is_empty() {
            continue;
        }
        for (j, v) in g.iter().enumerate() {
            if used[j] || v.words.is_empty() {
                continue;
            }
            let s = dice(&tb[i], u.words.len(), &gb[j], v.words.len());
            if s >= MIN_SIMILARITY {
                cand.push((s, i, j));
            }
        }
    }
    cand.sort_by(|a, b| {
        b.0.partial_cmp(&a.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.1.cmp(&b.1))
            .then(a.2.cmp(&b.2))
    });
    for (_, i, j) in cand {
        if m[i].is_none() && !used[j] {
            m[i] = Some(j);
            used[j] = true;
        }
    }
    // 3. Figures in order.
    let tf: Vec<usize> = (0..t.len())
        .filter(|&i| t[i].kind == Kind::Figure)
        .collect();
    let gf: Vec<usize> = (0..g.len())
        .filter(|&j| g[j].kind == Kind::Figure && !used[j])
        .collect();
    for (&i, &j) in tf.iter().zip(gf.iter()) {
        m[i] = Some(j);
    }
    m
}

/// True positives and the sizes of both sides, for precision / recall / F1.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Counts {
    pub tp: usize,
    pub truth: usize,
    pub got: usize,
}

impl Counts {
    pub fn precision(&self) -> Option<f64> {
        (self.got > 0).then(|| self.tp as f64 / self.got as f64)
    }
    pub fn recall(&self) -> Option<f64> {
        (self.truth > 0).then(|| self.tp as f64 / self.truth as f64)
    }
    pub fn f1(&self) -> Option<f64> {
        if self.truth + self.got == 0 {
            return None;
        }
        Some(2.0 * self.tp as f64 / (self.truth + self.got) as f64)
    }
    pub fn add(&mut self, o: &Counts) {
        self.tp += o.tp;
        self.truth += o.truth;
        self.got += o.got;
    }
}

/// `n / d` when `d` > 0.
pub fn ratio(n: usize, d: usize) -> Option<f64> {
    (d > 0).then(|| n as f64 / d as f64)
}

/// Every metric for one document (all plain counts, so they sum over a corpus).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Metrics {
    pub headings: Counts,
    /// Matched headings with the right level.
    pub heading_level_ok: usize,
    pub items: Counts,
    pub item_level_ok: usize,
    pub item_ordered_ok: usize,
    pub tables: Counts,
    /// Detected tables with the right number of rows and columns.
    pub table_shape_ok: usize,
    pub figures: Counts,
    /// Truth footnotes, and those found with their reference in the right block.
    pub notes: usize,
    pub notes_linked: usize,
    /// Truth units, and how many found a match.
    pub units: usize,
    pub matched: usize,
    /// Pairs of matched blocks, and pairs in the wrong relative order (Kendall τ distance).
    pub order_pairs: u64,
    pub order_inversions: u64,
    /// Neighbouring matched blocks out of order.
    pub order_errors: usize,
    /// Furniture tokens on the source pages, and those that leaked into the body.
    pub furniture: usize,
    pub furniture_leaked: usize,
    /// Words of the truth, words missing from the import, and extra words.
    pub words: usize,
    pub words_lost: usize,
    pub words_extra: usize,
    /// A few missing words, for the report.
    pub lost_examples: Vec<String>,
    /// A few words in the import that the truth does not have.
    pub extra_examples: Vec<String>,
}

impl Metrics {
    pub fn add(&mut self, o: &Metrics) {
        self.headings.add(&o.headings);
        self.heading_level_ok += o.heading_level_ok;
        self.items.add(&o.items);
        self.item_level_ok += o.item_level_ok;
        self.item_ordered_ok += o.item_ordered_ok;
        self.tables.add(&o.tables);
        self.table_shape_ok += o.table_shape_ok;
        self.figures.add(&o.figures);
        self.notes += o.notes;
        self.notes_linked += o.notes_linked;
        self.units += o.units;
        self.matched += o.matched;
        self.order_pairs += o.order_pairs;
        self.order_inversions += o.order_inversions;
        self.order_errors += o.order_errors;
        self.furniture += o.furniture;
        self.furniture_leaked += o.furniture_leaked;
        self.words += o.words;
        self.words_lost += o.words_lost;
        self.words_extra += o.words_extra;
        for w in &o.lost_examples {
            if self.lost_examples.len() < 12 && !self.lost_examples.contains(w) {
                self.lost_examples.push(w.clone());
            }
        }
    }

    pub fn heading_level_acc(&self) -> Option<f64> {
        ratio(self.heading_level_ok, self.headings.tp)
    }
    pub fn item_level_acc(&self) -> Option<f64> {
        ratio(self.item_level_ok, self.items.tp)
    }
    pub fn item_ordered_acc(&self) -> Option<f64> {
        ratio(self.item_ordered_ok, self.items.tp)
    }
    pub fn table_shape_acc(&self) -> Option<f64> {
        ratio(self.table_shape_ok, self.tables.tp)
    }
    pub fn note_link_acc(&self) -> Option<f64> {
        ratio(self.notes_linked, self.notes)
    }
    pub fn match_rate(&self) -> Option<f64> {
        ratio(self.matched, self.units)
    }
    /// Normalised Kendall τ distance (0 = perfect order).
    pub fn kendall(&self) -> Option<f64> {
        (self.order_pairs > 0).then(|| self.order_inversions as f64 / self.order_pairs as f64)
    }
    pub fn furniture_removal(&self) -> Option<f64> {
        ratio(self.furniture - self.furniture_leaked, self.furniture)
    }
    pub fn text_loss(&self) -> Option<f64> {
        ratio(self.words_lost, self.words)
    }
}

/// Every piece of body text: story blocks, table cells, captions, notes and
/// figure alt text — but not page furniture or the title.
pub fn body_text(doc: &Document) -> String {
    fn walk(b: &Block, s: &mut String) {
        s.push_str(&b.text());
        s.push('\n');
        if let Some(f) = &b.figure {
            s.push_str(&f.alt);
            s.push('\n');
        }
        if let Some(t) = &b.table {
            for c in t.rows.iter().flat_map(|r| r.cells.iter()) {
                for cb in &c.blocks {
                    if let Some(f) = &cb.figure {
                        s.push_str(&f.alt);
                        s.push('\n');
                    }
                }
            }
        }
    }
    let mut s = String::new();
    for b in doc.stories.iter().flat_map(|st| st.blocks.iter()) {
        walk(b, &mut s);
    }
    for n in &doc.notes {
        for b in &n.blocks {
            walk(b, &mut s);
        }
    }
    s
}

fn multiset(it: impl Iterator<Item = String>) -> HashMap<String, usize> {
    let mut m = HashMap::new();
    for w in it {
        *m.entry(w).or_insert(0) += 1;
    }
    m
}

fn note_text(doc: &Document, id: NoteId) -> Vec<String> {
    doc.note(id)
        .map(|n| {
            n.blocks
                .iter()
                .flat_map(|b| tokens(&b.text()).collect::<Vec<_>>())
                .collect()
        })
        .unwrap_or_default()
}

/// Compare an imported document with its ground truth. `furniture` holds the
/// running heads and folios printed on the source pages (PDF only).
pub fn compare(truth: &Document, got: &Document, furniture: &[String]) -> Metrics {
    let t = units(truth);
    let g = units(got);
    let m = match_units(&t, &g);
    let mut x = Metrics {
        units: t
            .iter()
            .filter(|u| !u.words.is_empty() || u.kind == Kind::Figure)
            .count(),
        matched: m.iter().filter(|j| j.is_some()).count(),
        ..Metrics::default()
    };

    // Structure.
    for u in &t {
        match u.kind {
            Kind::Heading(_) => x.headings.truth += 1,
            Kind::Item { .. } => x.items.truth += 1,
            Kind::Table { .. } => x.tables.truth += 1,
            Kind::Figure => x.figures.truth += 1,
            _ => {}
        }
    }
    for u in &g {
        match u.kind {
            Kind::Heading(_) => x.headings.got += 1,
            Kind::Item { .. } => x.items.got += 1,
            Kind::Table { .. } => x.tables.got += 1,
            Kind::Figure => x.figures.got += 1,
            _ => {}
        }
    }
    for (i, j) in m.iter().enumerate() {
        let Some(j) = *j else { continue };
        match (t[i].kind, g[j].kind) {
            (Kind::Heading(a), Kind::Heading(b)) => {
                x.headings.tp += 1;
                x.heading_level_ok += (a == b) as usize;
            }
            (
                Kind::Item {
                    level: la,
                    ordered: oa,
                },
                Kind::Item {
                    level: lb,
                    ordered: ob,
                },
            ) => {
                x.items.tp += 1;
                x.item_level_ok += (la == lb) as usize;
                x.item_ordered_ok += (oa == ob) as usize;
            }
            (Kind::Table { rows: ra, cols: ca }, Kind::Table { rows: rb, cols: cb }) => {
                x.tables.tp += 1;
                x.table_shape_ok += (ra == rb && ca == cb) as usize;
            }
            (Kind::Figure, Kind::Figure) => x.figures.tp += 1,
            _ => {}
        }
    }

    // Reading order over matched units.
    let mut seq: Vec<usize> = m.iter().filter_map(|j| *j).collect();
    // `m` is in truth order already.
    let n = seq.len();
    x.order_pairs = (n * n.saturating_sub(1) / 2) as u64;
    for a in 0..n {
        for b in a + 1..n {
            if seq[a] > seq[b] {
                x.order_inversions += 1;
            }
        }
    }
    x.order_errors = seq.windows(2).filter(|w| w[1] < w[0]).count();
    seq.clear();

    // Footnotes: match note bodies by text, then check the reference sits in
    // the block that matches the truth's referencing block.
    let referrer = |units: &[Unit], id: NoteId| units.iter().position(|u| u.notes.contains(&id));
    let mut got_notes: Vec<(NoteId, Vec<String>, bool)> = got
        .notes
        .iter()
        .map(|n| (n.id, note_text(got, n.id), false))
        .collect();
    for tn in &truth.notes {
        let Some(tu) = referrer(&t, tn.id) else {
            continue;
        };
        x.notes += 1;
        let tw = note_text(truth, tn.id);
        let tbag = bag(&tw);
        let best = got_notes
            .iter()
            .enumerate()
            .filter(|(_, (_, _, used))| !used)
            .map(|(k, (_, gw, _))| (k, dice(&tbag, tw.len(), &bag(gw), gw.len())))
            .filter(|&(_, s)| s >= MIN_SIMILARITY)
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        if let Some((k, _)) = best {
            got_notes[k].2 = true;
            let gid = got_notes[k].0;
            if let Some(gu) = referrer(&g, gid) {
                if m[tu] == Some(gu) {
                    x.notes_linked += 1;
                }
            }
        }
    }

    // Text loss: every word of the truth must be somewhere in the import.
    let tw = multiset(words(&body_text(truth)).collect::<Vec<_>>().into_iter());
    let gw = multiset(words(&body_text(got)).collect::<Vec<_>>().into_iter());
    x.words = tw.values().sum();
    let mut lost: Vec<(&String, usize)> = Vec::new();
    for (w, &n) in &tw {
        let have = gw.get(w).copied().unwrap_or(0);
        if have < n {
            x.words_lost += n - have;
            lost.push((w, n - have));
        }
    }
    lost.sort();
    x.lost_examples = lost.iter().take(8).map(|(w, _)| (*w).clone()).collect();
    let mut extra: Vec<&String> = Vec::new();
    for (w, &n) in &gw {
        let e = n.saturating_sub(tw.get(w).copied().unwrap_or(0));
        x.words_extra += e;
        if e > 0 {
            extra.push(w);
        }
    }
    extra.sort();
    x.extra_examples = extra.iter().take(8).map(|w| (*w).clone()).collect();

    // Furniture: running-head and folio tokens that turned up as extra body text.
    if !furniture.is_empty() {
        let f = multiset(furniture.iter().flat_map(|s| tokens(s).collect::<Vec<_>>()));
        let tt = multiset(tokens(&body_text(truth)).collect::<Vec<_>>().into_iter());
        let gt = multiset(tokens(&body_text(got)).collect::<Vec<_>>().into_iter());
        x.furniture = f.values().sum();
        for (w, &n) in &f {
            let extra = gt
                .get(w)
                .copied()
                .unwrap_or(0)
                .saturating_sub(tt.get(w).copied().unwrap_or(0));
            x.furniture_leaked += extra.min(n);
        }
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_model::doc::{Run, StyleSheet};
    use pm_model::page::{find_preset, PageSetup};
    use pm_model::Pt;

    fn doc(blocks: &[(Role, &str)]) -> Document {
        let mut d = Document::new(
            PageSetup::for_preset(&find_preset("A5").unwrap()),
            StyleSheet::book(Pt(10.0)),
        );
        let s = d.add_story();
        for (r, t) in blocks {
            d.push_block(s, *r, vec![Run::plain(*t)]);
        }
        d
    }

    #[test]
    fn identical_documents_are_perfect() {
        let a = doc(&[
            (Role::Heading(1), "A title here"),
            (Role::Paragraph, "Some words in a paragraph."),
            (
                Role::ListItem {
                    level: 1,
                    ordered: true,
                },
                "first item",
            ),
        ]);
        let m = compare(&a, &a.clone(), &[]);
        assert_eq!(m.headings.f1(), Some(1.0));
        assert_eq!(m.items.f1(), Some(1.0));
        assert_eq!(m.words_lost, 0);
        assert_eq!(m.order_inversions, 0);
    }

    #[test]
    fn detects_lost_words_order_and_roles() {
        let a = doc(&[
            (Role::Heading(1), "Alpha beta gamma"),
            (Role::Paragraph, "one two three four five"),
            (Role::Paragraph, "six seven eight nine ten"),
        ]);
        let b = doc(&[
            (Role::Paragraph, "six seven eight nine ten"),
            (Role::Paragraph, "Alpha beta gamma"),
            (Role::Paragraph, "one two three four"),
        ]);
        let m = compare(&a, &b, &[]);
        assert_eq!(m.headings.tp, 0);
        assert_eq!(m.headings.recall(), Some(0.0));
        assert_eq!(m.words_lost, 1);
        assert_eq!(m.lost_examples, vec!["five".to_string()]);
        assert_eq!(m.matched, 3);
        assert_eq!(m.order_inversions, 2);
        assert_eq!(m.order_errors, 1);
    }

    #[test]
    fn furniture_leaks_are_counted() {
        let a = doc(&[(Role::Paragraph, "body text only")]);
        let b = doc(&[(Role::Paragraph, "body text only"), (Role::Paragraph, "12")]);
        let m = compare(&a, &b, &["12".into(), "13".into()]);
        assert_eq!(m.furniture, 2);
        assert_eq!(m.furniture_leaked, 1);
        assert_eq!(m.furniture_removal(), Some(0.5));
    }
}
