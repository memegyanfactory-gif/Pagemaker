//! Document assembly: lines → paragraphs with de-hyphenation, paragraphs joined
//! across columns and pages (IMP-18), inline emphasis runs, footnotes, figures,
//! provenance and review flags.

use std::collections::{HashMap, HashSet};

use hayro_syntax::object::ObjectIdentifier;
use hayro_syntax::Pdf;
use pm_model::doc::{
    AssetId, Block, BlockId, Document, Emphasis, Figure, NoteId, NoteKind, Provenance, Role, Run,
    StyleSheet,
};
use pm_model::import::{Flag, ImportReport, Imported, SourceKind};
use pm_model::page::PageSetup;

use crate::geom::{self, Content};
use crate::rules::{self, furniture_key};
use crate::{images, pdf_text, xywh, ABlock, APage, Analysis, BlockKind};

/// Facts about the last emitted text block, for cross-column/page joins.
struct Tail {
    index: usize,
    page: u32,
    col_last: bool,
    last_full: bool,
    size: f32,
    font: u32,
}

pub fn build(
    pdf: &Pdf,
    a: Analysis<'_>,
    file_name: &str,
    setup: PageSetup,
    styles: StyleSheet,
) -> Imported {
    let mut doc = Document::new(setup, styles);
    let story = doc.add_story();
    let mut report = ImportReport {
        warnings: a.warnings.clone(),
        ..ImportReport::default()
    };

    // Metadata: the Info dictionary, else the largest text on page 1.
    let md = pdf.metadata();
    doc.meta.source = file_name.to_string();
    doc.meta.author = md
        .author
        .as_deref()
        .map(pdf_text)
        .unwrap_or_default()
        .trim()
        .to_string();
    doc.meta.title = md
        .title
        .as_deref()
        .map(pdf_text)
        .map(|t| t.trim().to_string())
        .filter(|t| usable_title(t))
        .unwrap_or_else(|| title_from_text(&a, file_name));

    // Running heads and feet, one entry per distinct (normalised) text.
    let mut seen = HashSet::new();
    for p in &a.pages {
        for (l, kind) in &p.furniture {
            let t = l.text();
            let header = *kind == BlockKind::Header
                || (*kind == BlockKind::PageNumber && l.bb[1] < p.height / 2.0);
            if seen.insert((header, furniture_key(&t))) {
                if header {
                    doc.furniture.headers.push(t);
                } else {
                    doc.furniture.footers.push(t);
                }
            }
        }
    }

    // Image-only pages (IMP-20).
    for p in &a.pages {
        if p.image_only {
            report.image_only_pages.push(p.number);
        }
    }
    if !report.image_only_pages.is_empty() {
        report.warnings.push(format!(
            "OCR needed: page(s) {} have no text layer (scanned images)",
            rules::list(&report.image_only_pages)
        ));
    }

    let repeats = crate::image_repeats(&a.pages);
    let npages = a.pages.len();
    let mut assets: HashMap<ObjectIdentifier, Option<AssetId>> = HashMap::new();
    let mut decorative = 0usize;
    let mut undecodable = Vec::new();
    let mut doubts: Vec<(BlockId, String)> = Vec::new();
    let mut blocks: Vec<Block> = Vec::new();
    let mut tail: Option<Tail> = None;

    for p in &a.pages {
        // Footnotes first, so body references can point at them.
        let mut notes: HashMap<String, NoteId> = HashMap::new();
        for b in p.blocks.iter().filter(|b| b.kind == BlockKind::Footnote) {
            let runs = make_runs(b, Role::Paragraph, &HashMap::new(), &mut HashSet::new());
            if runs.is_empty() {
                continue;
            }
            let mut nb = Block::new(BlockId(doc.fresh()), Role::Paragraph, runs);
            nb.prov = Some(prov(p, b, &a));
            if let Some(d) = &b.doubt {
                doubts.push((nb.id, d.clone()));
            }
            let id = doc.add_note(NoteKind::Footnote, vec![nb]);
            if let Some(m) = &b.note_mark {
                notes.entry(m.clone()).or_insert(id);
            }
        }
        let mut used = HashSet::new();

        for b in &p.blocks {
            match b.kind {
                BlockKind::Footnote => continue,
                BlockKind::Table => {
                    let Some(t) = &b.table else {
                        continue;
                    };
                    let mut tb = Block::new(BlockId(doc.fresh()), Role::Table, Vec::new());
                    tb.table = Some(Box::new(t.clone()));
                    tb.prov = Some(prov(p, b, &a));
                    blocks.push(tb);
                }
                BlockKind::Figure => {
                    let Content::Image(k) = b.g.content else {
                        continue;
                    };
                    let Some(stream) = p.images.get(k).and_then(|im| im.stream.as_ref()) else {
                        continue;
                    };
                    let id = stream.obj_id();
                    let count = repeats.get(&id).copied().unwrap_or(1);
                    if count >= 3 && count * 10 >= npages * 4 {
                        decorative += 1;
                        continue;
                    }
                    let asset = *assets.entry(id).or_insert_with(|| {
                        let file = images::extract(stream)?;
                        let name = format!("pdf-p{}-{}.{}", p.number, k + 1, file.ext);
                        Some(doc.add_asset(name, file.mime, file.bytes, file.width, file.height))
                    });
                    let Some(asset) = asset else {
                        undecodable.push(p.number);
                        continue;
                    };
                    let width = (b.g.bb[2] - b.g.bb[0]) / col_width(p, b.g.col).max(1.0);
                    let mut fb = Block::new(BlockId(doc.fresh()), Role::Figure, Vec::new());
                    fb.figure = Some(Figure {
                        asset,
                        alt: String::new(),
                        width: width.clamp(0.05, 1.0),
                    });
                    fb.prov = Some(prov(p, b, &a));
                    blocks.push(fb);
                }
                kind => {
                    let role = role_of(kind);
                    let runs = make_runs(b, role, &notes, &mut used);
                    if runs
                        .iter()
                        .all(|r| r.text.trim().is_empty() && r.note.is_none())
                    {
                        continue;
                    }
                    // Paragraph continued from the previous column or page?
                    if role == Role::Paragraph {
                        if let Some(t) = &tail {
                            if continues(t, &blocks[t.index], p, b) {
                                append_runs(&mut blocks[t.index].runs, runs);
                                // Figures that sat between the two halves now follow it.
                                tail = Some(Tail {
                                    index: t.index,
                                    page: p.number,
                                    col_last: b.col_last,
                                    last_full: last_full(p, b),
                                    size: b.g.size(),
                                    font: main_font(b),
                                });
                                continue;
                            }
                        }
                    }
                    let mut nb = Block::new(BlockId(doc.fresh()), role, runs);
                    if let (Role::ListItem { ordered: true, .. }, Some(s)) = (role, b.start) {
                        let prev_item = blocks.last().is_some_and(|x| {
                            matches!(x.role, Role::ListItem { ordered: true, .. })
                        });
                        if !prev_item || s == 1 {
                            nb.list_start = Some(s);
                        }
                    }
                    nb.prov = Some(prov(p, b, &a));
                    if let Some(d) = &b.doubt {
                        doubts.push((nb.id, d.clone()));
                    } else if b.confidence < 0.7 {
                        doubts.push((nb.id, "low confidence in the role".into()));
                    }
                    blocks.push(nb);
                    let can_continue = matches!(role, Role::Paragraph | Role::ListItem { .. });
                    tail = can_continue.then(|| Tail {
                        index: blocks.len() - 1,
                        page: p.number,
                        col_last: b.col_last,
                        last_full: last_full(p, b),
                        size: b.g.size(),
                        font: main_font(b),
                    });
                    continue;
                }
            }
        }
        // Body superscripts that matched no note stay as superscript text; notes
        // with no reference keep their text in the notes list.
    }

    // A caption next to its figure becomes the figure's caption (Block::runs).
    let mut merged: Vec<Block> = Vec::with_capacity(blocks.len());
    let mut i = 0;
    while i < blocks.len() {
        let b = &blocks[i];
        let next = blocks.get(i + 1);
        let same_page = |x: &Block, y: &Block| {
            x.prov.as_ref().and_then(|p| p.page) == y.prov.as_ref().and_then(|p| p.page)
        };
        if b.role == Role::Figure && b.runs.is_empty() {
            if let Some(n) = next.filter(|n| n.role == Role::Caption && same_page(b, n)) {
                let mut f = b.clone();
                f.runs = n.runs.clone();
                merged.push(f);
                i += 2;
                continue;
            }
        }
        if b.role == Role::Caption {
            if let Some(n) =
                next.filter(|n| n.role == Role::Figure && n.runs.is_empty() && same_page(b, n))
            {
                let mut f = n.clone();
                f.runs = b.runs.clone();
                merged.push(f);
                i += 2;
                continue;
            }
        }
        merged.push(b.clone());
        i += 1;
    }
    for b in merged {
        doc.push(story, b);
    }

    if decorative > 0 {
        report.warnings.push(format!(
            "{decorative} repeated decorative image(s) (logos, page ornaments) were skipped"
        ));
    }
    if !undecodable.is_empty() {
        undecodable.dedup();
        report.warnings.push(format!(
            "Some images could not be decoded (page(s) {})",
            rules::list(&undecodable)
        ));
    }

    doc.assign_ids();
    let ids: HashSet<BlockId> = doc
        .stories
        .iter()
        .flat_map(|s| s.blocks.iter())
        .chain(doc.notes.iter().flat_map(|n| n.blocks.iter()))
        .map(|b| b.id)
        .collect();
    report.flags = doubts
        .into_iter()
        .filter(|(id, _)| ids.contains(id))
        .map(|(block, reason)| Flag { block, reason })
        .collect();
    report.count(&doc);
    Imported {
        doc,
        kind: SourceKind::Pdf,
        report,
    }
}

fn role_of(kind: BlockKind) -> Role {
    match kind {
        BlockKind::Heading(l) => Role::Heading(l.clamp(1, 6)),
        BlockKind::ListItem { level, ordered } => Role::ListItem { level, ordered },
        BlockKind::Caption => Role::Caption,
        BlockKind::Code => Role::Code,
        BlockKind::Figure => Role::Figure,
        _ => Role::Paragraph,
    }
}

fn main_font(b: &ABlock) -> u32 {
    b.g.lines.last().map(|l| l.main_font()).unwrap_or(0)
}

fn prov(p: &APage<'_>, b: &ABlock, a: &Analysis<'_>) -> Provenance {
    let source_style = b.g.lines.first().map(|l| {
        let name = a
            .fonts
            .get(l.main_font() as usize)
            .map(|f| f.name.as_str())
            .unwrap_or("");
        format!(
            "{} {:.1}pt",
            if name.is_empty() { "?" } else { name },
            b.g.size()
        )
    });
    Provenance {
        page: Some(p.number),
        bbox: Some(xywh(b.g.bb)),
        confidence: Some(b.confidence),
        labelled_by: Some(b.labelled_by.to_string()),
        source_style,
    }
}

fn col_bounds(p: &APage<'_>, col: Option<usize>) -> (f32, f32) {
    let (x0, x1) = p.text_x;
    match col {
        Some(c) if !p.gutters.is_empty() => {
            let left = if c == 0 { x0 } else { p.gutters[c - 1].1 };
            let right = p.gutters.get(c).map(|g| g.0).unwrap_or(x1);
            (left, right)
        }
        _ => (x0, x1),
    }
}

fn col_width(p: &APage<'_>, col: Option<usize>) -> f32 {
    let (l, r) = col_bounds(p, col);
    r - l
}

/// The block's last line runs to the right edge of its column.
fn last_full(p: &APage<'_>, b: &ABlock) -> bool {
    let Some(last) = b.g.lines.last() else {
        return false;
    };
    let (_, right) = col_bounds(p, b.g.col);
    let right = b.g.lines.iter().map(|l| l.bb[2]).fold(right, f32::max);
    last.bb[2] >= right - 1.0 * last.size
}

fn first_indented(p: &APage<'_>, b: &ABlock) -> bool {
    let Some(first) = b.g.lines.first() else {
        return false;
    };
    let tol = 0.5 * first.size;
    match b.g.lines.get(1) {
        Some(second) => first.bb[0] > second.bb[0] + tol,
        None => {
            let (left, _) = col_bounds(p, b.g.col);
            first.bb[0] > left + tol
        }
    }
}

/// Does block `b` continue the paragraph in `prev` across a column or page break?
fn continues(t: &Tail, prev: &Block, p: &APage<'_>, b: &ABlock) -> bool {
    if !matches!(prev.role, Role::Paragraph | Role::ListItem { .. }) {
        return false;
    }
    let boundary = t.col_last || b.col_first || t.page != p.number;
    if !boundary {
        return false;
    }
    let size = b.g.size();
    if (t.size - size).abs() > 0.6 || (t.font != main_font_first(b) && t.size != size) {
        return false;
    }
    let prev_text = prev.text();
    let prev_text = prev_text.trim_end();
    let hyphen = prev_text.ends_with(['-', '\u{2010}', '\u{AD}']);
    let open = !geom::ends_sentence(prev_text);
    let next_text = b.text();
    let lower = next_text
        .chars()
        .find(|c| c.is_alphanumeric())
        .is_some_and(|c| c.is_lowercase());
    (open || hyphen) && (lower || (t.last_full && !first_indented(p, b)))
}

fn main_font_first(b: &ABlock) -> u32 {
    b.g.lines.first().map(|l| l.main_font()).unwrap_or(0)
}

#[derive(Clone, Copy, PartialEq)]
enum Sep {
    None,
    Space,
    Line,
}

/// Turn a block's words into runs: inline bold/italic/superscript/code emphasis,
/// line ends joined with de-hyphenation, footnote marks replaced by note refs.
fn make_runs(
    b: &ABlock,
    role: Role,
    notes: &HashMap<String, NoteId>,
    used: &mut HashSet<NoteId>,
) -> Vec<Run> {
    let code = role == Role::Code;
    let heading = role.is_heading();
    let caption = role == Role::Caption;
    let words = || b.g.lines.iter().flat_map(|l| l.words.iter());
    let total: usize = words()
        .map(|w| w.text.chars().count())
        .sum::<usize>()
        .max(1);
    let share = |f: &dyn Fn(&geom::Word) -> bool| {
        words()
            .filter(|w| f(w))
            .map(|w| w.text.chars().count())
            .sum::<usize>() as f32
            / total as f32
    };
    let bold_all = share(&|w| w.bold) > 0.9;
    let italic_all = share(&|w| w.italic) > 0.9;
    let mono_some = share(&|w| w.mono) < 0.5;
    let drop_bold = heading || (caption && bold_all);
    let drop_italic = (heading || caption) && italic_all;

    // Code keeps its indentation: leading spaces from the line's offset.
    let left = b.g.lines.iter().map(|l| l.bb[0]).fold(f32::MAX, f32::min);
    let char_w = {
        let (w, n) = words().fold((0.0f32, 0usize), |(w, n), x| {
            (w + x.bb[2] - x.bb[0], n + x.text.chars().count())
        });
        if n > 0 {
            w / n as f32
        } else {
            1.0
        }
    };
    // Tokens with their separators.
    let mut toks: Vec<(String, Sep, &geom::Word)> = Vec::new();
    for (li, l) in b.g.lines.iter().enumerate() {
        for (wi, w) in l.words.iter().enumerate() {
            if code && wi == 0 && char_w > 0.0 {
                let n = ((l.bb[0] - left) / char_w).round().clamp(0.0, 80.0) as usize;
                if n > 0 {
                    let sep = if li == 0 { Sep::None } else { Sep::Line };
                    toks.push((" ".repeat(n), sep, w));
                    toks.push((w.text.clone(), Sep::None, w));
                    continue;
                }
            }
            let sep = if wi == 0 {
                if li == 0 {
                    Sep::None
                } else {
                    Sep::Line
                }
            } else if w.space_before {
                Sep::Space
            } else {
                Sep::None
            };
            toks.push((w.text.clone(), sep, w));
        }
    }
    // Strip a list marker / footnote number.
    let mut strip = b.strip;
    while strip > 0 && !toks.is_empty() {
        let n = toks[0].0.chars().count();
        if n <= strip {
            strip -= n;
            toks.remove(0);
        } else {
            let cut: usize = toks[0].0.chars().take(strip).map(char::len_utf8).sum();
            toks[0].0.drain(..cut);
            strip = 0;
        }
    }
    if let Some(t) = toks.first_mut() {
        t.1 = Sep::None;
    }

    let mut runs: Vec<Run> = Vec::new();
    for (text, sep, w) in toks {
        let sep_str = match sep {
            Sep::None => "",
            Sep::Space => " ",
            Sep::Line if code => "\n",
            Sep::Line => line_join(&mut runs, &text),
        };
        if w.sup {
            if let Some(&id) = notes.get(&text) {
                if used.insert(id) {
                    if let Some(last) = runs.last_mut().filter(|r| r.note.is_none()) {
                        last.text.push_str(sep_str);
                    }
                    runs.push(Run::note_ref(id));
                    continue;
                }
            }
        }
        let emphasis = Emphasis {
            bold: w.bold && !drop_bold,
            italic: w.italic && !drop_italic,
            superscript: w.sup,
            code: w.mono && !code && mono_some,
            ..Emphasis::default()
        };
        match runs.last_mut() {
            Some(last) if last.note.is_none() && last.emphasis == emphasis => {
                last.text.push_str(sep_str);
                last.text.push_str(&text);
            }
            Some(last) if last.note.is_none() => {
                last.text.push_str(sep_str);
                runs.push(Run::styled(text, emphasis));
            }
            Some(_) => runs.push(Run::styled(format!("{sep_str}{text}"), emphasis)),
            None => runs.push(Run::styled(text, emphasis)),
        }
    }
    runs.retain(|r| !r.text.is_empty() || r.note.is_some());
    runs
}

/// Separator between the end of a line and the next word; removes a soft line-end
/// hyphen when the joined word is plausible (IMP-18).
fn line_join(runs: &mut [Run], next: &str) -> &'static str {
    let Some(last) = runs.iter_mut().rev().find(|r| r.note.is_none()) else {
        return " ";
    };
    if last.text.ends_with('\u{AD}') {
        last.text.pop();
        return "";
    }
    if last.text.ends_with(['-', '\u{2010}']) {
        if dehyphenate(&last.text, next) {
            last.text.pop();
        }
        return "";
    }
    " "
}

/// Should the hyphen at the end of `prev` be removed when joining with `next`?
/// Only lower-case letters on both sides, and only where the English hyphenation
/// patterns allow a break at exactly that point; otherwise the hyphen is real
/// (compounds such as "e-mail", "Jean-Paul", "well-known" split at the hyphen).
pub(crate) fn dehyphenate(prev: &str, next: &str) -> bool {
    let body = prev.trim_end_matches(['-', '\u{2010}']);
    let a: Vec<char> = body
        .chars()
        .rev()
        .take_while(|c| c.is_alphabetic())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let b: Vec<char> = next.chars().take_while(|c| c.is_alphabetic()).collect();
    if a.len() < 2 || b.len() < 2 {
        return false;
    }
    if !a[a.len() - 1].is_lowercase() || !b[0].is_lowercase() {
        return false;
    }
    // A hyphen inside the first half means a compound ("state-of-the-").
    if body.ends_with(|c: char| !c.is_alphabetic()) {
        return false;
    }
    let joined: String = a
        .iter()
        .chain(b.iter())
        .flat_map(|c| c.to_lowercase())
        .collect();
    if joined.chars().count() != a.len() + b.len() {
        return false;
    }
    let mut pos = 0;
    for syl in hypher::hyphenate(&joined, hypher::Lang::English) {
        pos += syl.chars().count();
        if pos == a.len() {
            return true;
        }
        if pos > a.len() {
            break;
        }
    }
    false
}

/// Append the runs of a continued paragraph, joining at the break.
fn append_runs(runs: &mut Vec<Run>, more: Vec<Run>) {
    let first = more
        .iter()
        .find(|r| r.note.is_none())
        .map(|r| r.text.clone())
        .unwrap_or_default();
    let sep = line_join(runs, &first);
    let mut more = more.into_iter();
    if let Some(next) = more.next() {
        match runs.last_mut() {
            Some(last)
                if last.note.is_none() && next.note.is_none() && last.emphasis == next.emphasis =>
            {
                last.text.push_str(sep);
                last.text.push_str(&next.text);
            }
            Some(last) if last.note.is_none() => {
                last.text.push_str(sep);
                runs.push(next);
            }
            _ => {
                let mut n = next;
                if n.note.is_none() {
                    n.text.insert_str(0, sep);
                }
                runs.push(n);
            }
        }
    }
    runs.extend(more);
}

fn usable_title(t: &str) -> bool {
    let l = t.to_lowercase();
    !(l.is_empty()
        || l == "untitled"
        || l.starts_with("microsoft word - ")
        || l.starts_with("untitled-")
        || [
            ".doc", ".docx", ".pdf", ".indd", ".tex", ".dvi", ".rtf", ".odt", ".qxp", ".ps",
        ]
        .iter()
        .any(|e| l.ends_with(e)))
}

fn title_from_text(a: &Analysis<'_>, file_name: &str) -> String {
    let best = a.pages.first().and_then(|p| {
        p.blocks
            .iter()
            .filter(|b| b.is_text())
            .max_by(|x, y| x.g.size().total_cmp(&y.g.size()))
    });
    match best {
        Some(b) => {
            let t = b.text();
            let t: String = t.chars().take(200).collect();
            t.trim().to_string()
        }
        None => std::path::Path::new(file_name)
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dehyphenation_rules() {
        assert!(dehyphenate("exam-", "ple"));
        assert!(dehyphenate("hyphen-", "ation,"));
        assert!(!dehyphenate("e-", "mail"));
        assert!(!dehyphenate("Jean-", "Paul"));
        assert!(!dehyphenate("state-of-the-", "art"));
        assert!(!dehyphenate("well-", "Known"));
    }
}
