//! Rules over the geometry: running heads/feet and folios (IMP-17), structure-tree
//! roles (IMP-15), body size, heading levels, lists, captions, code and footnotes
//! (IMP-19), and page-level warnings (IMP-16, IMP-20).

use std::collections::HashMap;

use hayro_syntax::object::ObjectIdentifier;

use crate::geom::{self, Content, Line};
use crate::interp::FontInfo;
use crate::tags::{TagRole, Tags};
use crate::{ABlock, APage, Analysis, BlockKind};

/// A list marker at the start of a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Marker {
    /// Length of the marker in characters (without the following space).
    pub chars: usize,
    pub ordered: bool,
    pub start: Option<u32>,
}

const BULLETS: &[char] = &[
    '•', '◦', '▪', '▫', '‣', '⁃', '●', '○', '■', '□', '–', '—', '-', '*', '·', '➢', '►', '✓',
    // Symbol / Wingdings bullets mapped to the private use area.
    '\u{F0B7}', '\u{F0A7}',
];

/// Detect a list marker: bullets (•, –, -, *, …) or numbering (1. 1) a. a) (i) (1)).
pub fn list_marker(text: &str) -> Option<Marker> {
    let t = text.trim_start();
    let mut chars = t.chars();
    let first = chars.next()?;
    let rest: &str = chars.as_str();
    if BULLETS.contains(&first) {
        // The bullet must be followed by white space and then text.
        let after = rest.strip_prefix(' ')?;
        if after.trim().is_empty() {
            return None;
        }
        // "- 5" is more likely a minus sign than a bullet.
        if (first == '-' || first == '–') && after.starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        return Some(Marker {
            chars: 1,
            ordered: false,
            start: None,
        });
    }
    // Numbered: optional "(", label, then "." or ")", then a space.
    let (paren, body) = match t.strip_prefix('(') {
        Some(b) => (true, b),
        None => (false, t),
    };
    let label: String = body.chars().take_while(|c| c.is_alphanumeric()).collect();
    if label.is_empty() || label.chars().count() > 4 {
        return None;
    }
    let after = &body[label.len()..];
    let close = after.chars().next()?;
    let ok_close = if paren {
        close == ')'
    } else {
        close == '.' || close == ')'
    };
    if !ok_close {
        return None;
    }
    let tail = &after[close.len_utf8()..];
    if !tail.starts_with(' ') || tail.trim().is_empty() {
        return None;
    }
    let start = if label.chars().all(|c| c.is_ascii_digit()) {
        if label.len() > 3 {
            return None;
        }
        label.parse::<u32>().ok()
    } else if let Some(v) = roman(&label) {
        Some(v)
    } else if label.chars().count() == 1 && label.chars().all(|c| c.is_ascii_lowercase()) {
        Some(label.as_bytes()[0] as u32 - b'a' as u32 + 1)
    } else if paren && label.chars().count() == 1 && label.chars().all(|c| c.is_ascii_uppercase()) {
        Some(label.as_bytes()[0] as u32 - b'A' as u32 + 1)
    } else {
        return None;
    };
    let chars = paren as usize + label.chars().count() + 1;
    Some(Marker {
        chars,
        ordered: true,
        start,
    })
}

/// Lower-case roman numerals (i … xxxix).
fn roman(s: &str) -> Option<u32> {
    if s.is_empty() || !s.chars().all(|c| matches!(c, 'i' | 'v' | 'x')) {
        return None;
    }
    let val = |c| match c {
        'i' => 1,
        'v' => 5,
        _ => 10,
    };
    let cs: Vec<u32> = s.chars().map(val).collect();
    let mut total = 0i32;
    for (i, &v) in cs.iter().enumerate() {
        if cs.get(i + 1).is_some_and(|&n| n > v) {
            total -= v as i32;
        } else {
            total += v as i32;
        }
    }
    (total > 0).then_some(total as u32)
}

/// Normalise a running head for comparison: case, digit runs and spacing.
pub fn furniture_key(t: &str) -> String {
    let mut out = String::new();
    let mut last_digit = false;
    for c in t.chars() {
        if c.is_ascii_digit() {
            if !last_digit {
                out.push('#');
            }
            last_digit = true;
            continue;
        }
        last_digit = false;
        if c.is_whitespace() {
            if !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.extend(c.to_lowercase());
        }
    }
    out.trim().to_string()
}

/// A bare folio: "12", "- 12 -", "Page 12", "12 of 40", "xii".
pub fn is_page_number(t: &str) -> bool {
    let k = furniture_key(t);
    let k = k.trim_matches(|c: char| c == '-' || c == '–' || c == '—' || c == ' ' || c == '|');
    let k = k.strip_prefix("page").map(str::trim).unwrap_or(k);
    let k = k.strip_prefix("p.").map(str::trim).unwrap_or(k);
    if k == "#" {
        return true;
    }
    if let Some((a, b)) = k.split_once(" of ").or_else(|| k.split_once('/')) {
        if a.trim() == "#" && b.trim() == "#" {
            return true;
        }
    }
    k.len() <= 6 && roman(k).is_some()
}

/// Marker level for italic body-size headings until levels are ranked.
const ITALIC_HEADING: u8 = 250;

/// Find running headers, footers and folios (IMP-17). Keys are (page index, line
/// index); a line qualifies when it sits in the top/bottom 8% band and either
/// repeats (digits normalised) on at least 40% of pages, is a bare page number,
/// or is marked as an artifact in a tagged PDF, or is a short line, smaller than
/// the typical text, that repeats a heading from the body (chapter-title running
/// heads, often in capitals).
pub fn furniture(pages: &[(&[Line], f32)]) -> HashMap<(usize, usize), BlockKind> {
    let n = pages.len();
    let mut counts: HashMap<(bool, String), Vec<usize>> = HashMap::new();
    // Body text outside the bands, normalised, lines in column/vertical order, so
    // a heading broken over two lines still matches.
    let mut body = String::from(" ");
    let mut sizes: Vec<f32> = pages
        .iter()
        .flat_map(|(ls, _)| ls.iter().map(|l| l.size))
        .collect();
    sizes.sort_by(|a, b| a.total_cmp(b));
    let median = sizes.get(sizes.len() / 2).copied().unwrap_or(10.0);
    for (lines, h) in pages.iter() {
        let mut ls: Vec<&Line> = lines
            .iter()
            .filter(|l| geom::in_band(l, *h).is_none())
            .collect();
        ls.sort_by(|a, b| {
            a.col
                .map_or(-1, |c| c as i64)
                .cmp(&b.col.map_or(-1, |c| c as i64))
                .then(a.v.total_cmp(&b.v))
        });
        for l in ls {
            body.push_str(&furniture_key(&l.text()));
            body.push(' ');
        }
    }
    for (pi, (lines, h)) in pages.iter().enumerate() {
        for l in lines.iter() {
            if let Some(top) = geom::in_band(l, *h) {
                let key = furniture_key(&l.text());
                if key.is_empty() {
                    continue;
                }
                let e = counts.entry((top, key)).or_default();
                if !e.contains(&pi) {
                    e.push(pi);
                }
            }
        }
    }
    let need = ((n as f32) * 0.4).ceil().max(2.0) as usize;
    let mut out = HashMap::new();
    for (pi, (lines, h)) in pages.iter().enumerate() {
        for (li, l) in lines.iter().enumerate() {
            let Some(top) = geom::in_band(l, *h) else {
                continue;
            };
            let text = l.text();
            let kind = if top {
                BlockKind::Header
            } else {
                BlockKind::Footer
            };
            let artifact = l.words.iter().all(|w| w.artifact);
            // Alternating heads (book title on left pages, chapter on right
            // pages) only appear on one side: count them against that side.
            let repeats = n >= 2
                && counts
                    .get(&(top, furniture_key(&text)))
                    .is_some_and(|p| {
                        let one_side = p.iter().all(|&i| i % 2 == p[0] % 2);
                        let need_side = ((n as f32 / 2.0) * 0.4).ceil().max(2.0) as usize;
                        p.len() >= need || (one_side && p.len() >= need_side)
                    });
            let key = furniture_key(&text);
            let caps = text.chars().any(|c| c.is_alphabetic())
                && text.chars().filter(|c| c.is_alphabetic()).all(|c| c.is_uppercase());
            let echoes_heading = n >= 2
                && (l.size < 0.97 * median || (caps && l.size < 1.15 * median))
                && key.chars().filter(|c| c.is_alphabetic()).count() >= 4
                && key.split(' ').count() <= 12
                && body.contains(&format!(" {key} "));
            if is_page_number(&text) {
                out.insert((pi, li), BlockKind::PageNumber);
            } else if repeats || artifact || echoes_heading {
                out.insert((pi, li), kind);
            }
        }
    }
    out
}

/// Use the structure tree for roles and, where it covers the page, for order (IMP-15).
pub fn apply_tags(blocks: &mut [ABlock], tags: &Tags, page: Option<ObjectIdentifier>) {
    let mut orders: Vec<Option<usize>> = Vec::with_capacity(blocks.len());
    for b in blocks.iter_mut() {
        if !b.is_text() {
            orders.push(None);
            continue;
        }
        let mut votes: Vec<(TagRole, usize)> = Vec::new();
        let mut first: Option<usize> = None;
        for w in b.g.lines.iter().flat_map(|l| l.words.iter()) {
            let Some(t) = w.mcid.and_then(|m| tags.get(page, m)) else {
                continue;
            };
            first = Some(first.map_or(t.order, |f| f.min(t.order)));
            let n = w.text.chars().count();
            match votes.iter_mut().find(|(r, _)| *r == t.role) {
                Some(v) => v.1 += n,
                None => votes.push((t.role, n)),
            }
        }
        // Labels vote with their list item.
        let role = votes
            .iter()
            .filter(|(r, _)| !matches!(r, TagRole::Label(_)))
            .max_by_key(|v| v.1)
            .or_else(|| votes.iter().max_by_key(|v| v.1))
            .map(|v| v.0);
        b.tag = role.map(|r| match r {
            TagRole::Label(d) => TagRole::ListItem(d),
            r => r,
        });
        orders.push(first);
    }
    // Reorder text blocks by structure order when nearly all of them are tagged.
    let text_slots: Vec<usize> = (0..blocks.len()).filter(|&i| blocks[i].is_text()).collect();
    let tagged = text_slots.iter().filter(|&&i| orders[i].is_some()).count();
    if text_slots.len() >= 2 && tagged * 10 >= text_slots.len() * 9 {
        let mut sorted = text_slots.clone();
        sorted.sort_by_key(|&i| (orders[i].unwrap_or(usize::MAX), i));
        let taken: Vec<ABlock> = sorted.iter().map(|&i| blocks[i].clone()).collect();
        for (slot, b) in text_slots.iter().zip(taken) {
            blocks[*slot] = b;
        }
    }
}

/// Body size: the character-weighted mode of text sizes (0.5 pt bins).
pub fn body_size(pages: &[APage<'_>]) -> f32 {
    let mut hist: HashMap<i32, usize> = HashMap::new();
    for b in pages.iter().flat_map(|p| p.blocks.iter()) {
        for w in b.g.lines.iter().flat_map(|l| l.words.iter()) {
            if w.sup {
                continue;
            }
            *hist.entry((w.size * 2.0).round() as i32).or_default() += w.text.chars().count();
        }
    }
    hist.into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
        .map(|(k, _)| k as f32 / 2.0)
        .unwrap_or(10.0)
}

fn caption_like(t: &str) -> bool {
    let t = t.trim_start();
    let lower = t.to_lowercase();
    for p in [
        "figure",
        "fig.",
        "fig ",
        "table",
        "tab.",
        "chart",
        "plate",
        "exhibit",
        "listing",
        "illustration",
    ] {
        if let Some(rest) = lower.strip_prefix(p) {
            let rest = rest.trim_start();
            if rest.starts_with(|c: char| c.is_ascii_digit())
                || rest.starts_with(['i', 'v', 'x'])
                    && rest.chars().take_while(|c| c.is_alphabetic()).count() <= 4
            {
                return t.starts_with(|c: char| c.is_uppercase());
            }
        }
    }
    false
}

/// Footnote mark at the start of a block: a (usually superscript) number or symbol.
fn note_mark(b: &ABlock) -> Option<(String, usize)> {
    let first = b.g.lines.first()?.words.first()?;
    let t = &first.text;
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    let sym: String = t
        .chars()
        .take_while(|c| matches!(c, '*' | '†' | '‡' | '§'))
        .collect();
    let mark = if !digits.is_empty() && digits.len() <= 3 {
        digits
    } else if !sym.is_empty() {
        sym
    } else {
        return None;
    };
    // The mark must stand alone (superscript, or followed by a space/punctuation).
    let rest = &t[mark.len()..];
    let alone = first.sup || rest.is_empty() || rest.starts_with(['.', ')', ' ']);
    if !alone {
        return None;
    }
    let mut strip = mark.chars().count();
    if rest.starts_with(['.', ')']) {
        strip += 1;
    }
    Some((mark, strip))
}

/// Assign roles to every text block (IMP-19).
pub fn classify(pages: &mut [APage<'_>], fonts: &[FontInfo], body: f32) {
    let _ = fonts;
    // Column boundaries.
    for p in pages.iter_mut() {
        let mut seen_first: Vec<Option<usize>> = Vec::new();
        let mut last: HashMap<Option<usize>, usize> = HashMap::new();
        for (i, b) in p.blocks.iter_mut().enumerate() {
            if !b.is_text() {
                continue;
            }
            if !seen_first.contains(&b.g.col) {
                seen_first.push(b.g.col);
                b.col_first = true;
            }
            last.insert(b.g.col, i);
        }
        for (_, i) in last {
            p.blocks[i].col_last = true;
        }
    }

    // First pass: kinds from tags and rules; heading candidates get level 0.
    let mut heading_sizes: Vec<f32> = Vec::new();
    for p in pages.iter_mut() {
        let h = p.height;
        let images: Vec<[f32; 4]> = p
            .blocks
            .iter()
            .filter(|b| !b.is_text())
            .map(|b| b.g.bb)
            .collect();
        for b in p.blocks.iter_mut() {
            if !b.is_text() {
                b.kind = BlockKind::Figure;
                b.confidence = 0.9;
                continue;
            }
            let text = b.text();
            let size = b.g.size();
            let lines = b.g.lines.len();
            let chars = text.chars().count();
            let bold = share(b, |l| l.bold_share());
            let mono = share(b, |l| l.mono_share());
            let marker = b.g.lines.first().and_then(|l| list_marker(&l.text()));

            if let Some(tag) = b.tag {
                b.labelled_by = "pdf-tags";
                b.confidence = 0.9;
                match tag {
                    TagRole::Heading(l) => {
                        b.kind = BlockKind::Heading(l);
                        continue;
                    }
                    TagRole::ListItem(d) | TagRole::Label(d) => {
                        let m = marker;
                        b.kind = BlockKind::ListItem {
                            level: d.clamp(1, 6),
                            ordered: m.is_some_and(|m| m.ordered),
                        };
                        if let Some(m) = m {
                            b.strip = m.chars;
                            b.start = m.start;
                        }
                        continue;
                    }
                    TagRole::Caption => {
                        b.kind = BlockKind::Caption;
                        continue;
                    }
                    TagRole::Code => {
                        b.kind = BlockKind::Code;
                        continue;
                    }
                    TagRole::Table => {
                        b.kind = BlockKind::Body;
                        b.confidence = 0.5;
                        b.doubt = Some("table content imported as text".into());
                        continue;
                    }
                    TagRole::Figure => {
                        b.kind = BlockKind::Body;
                        b.confidence = 0.5;
                        b.doubt = Some("text inside a tagged figure".into());
                        continue;
                    }
                    // Paragraphs, notes, quotes and unknown roles: run the rules too.
                    _ => {
                        b.labelled_by = "rules";
                        b.confidence = 0.8;
                    }
                }
            }

            if let Some(m) = marker {
                b.kind = BlockKind::ListItem {
                    level: 1,
                    ordered: m.ordered,
                };
                b.strip = m.chars;
                b.start = m.start;
                b.confidence = if m.ordered { 0.75 } else { 0.85 };
                continue;
            }
            if caption_like(&text) && size <= body * 1.08 && lines <= 8 {
                b.kind = BlockKind::Caption;
                let near = images.iter().any(|im| {
                    let below = b.g.bb[1] - im[3];
                    let above = im[1] - b.g.bb[3];
                    (-2.0..=4.0 * body).contains(&below) || (-2.0..=4.0 * body).contains(&above)
                });
                if near {
                    b.confidence = 0.85;
                } else {
                    b.confidence = 0.6;
                    b.doubt = Some("caption-like text with no image next to it".into());
                }
                continue;
            }
            if mono > 0.8 && size <= body * 1.1 {
                b.kind = BlockKind::Code;
                b.confidence = 0.8;
                continue;
            }
            // Footnote candidates: small text low on the page starting with a mark.
            if size <= body * 0.92 && b.g.bb[1] > h * 0.55 {
                if let Some((mark, strip)) = note_mark(b) {
                    b.kind = BlockKind::Footnote;
                    b.note_mark = Some(mark);
                    b.strip = strip;
                    b.confidence = 0.6;
                    continue;
                }
            }
            let short = lines <= 4 && chars <= 300;
            if size >= body * 1.12 && short {
                b.kind = BlockKind::Heading(0);
                b.confidence = if size >= body * 1.3 { 0.85 } else { 0.7 };
                if b.tag == Some(TagRole::Paragraph) {
                    b.kind = BlockKind::Body;
                    b.doubt = Some("tagged as a paragraph but set large like a heading".into());
                    b.confidence = 0.5;
                } else {
                    heading_sizes.push(size);
                }
                continue;
            }
            if bold > 0.9
                && size >= body * 0.95
                && lines <= 2
                && chars <= 120
                && !geom::ends_sentence(&text)
                && b.tag != Some(TagRole::Paragraph)
            {
                b.kind = BlockKind::Heading(0);
                b.confidence = 0.6;
                b.doubt = Some("bold short line at body size looks like a heading".into());
                continue;
            }
            let italic = share(b, |l| l.italic_share());
            if italic > 0.9
                && (body * 0.95..body * 1.12).contains(&size)
                && lines == 1
                && chars <= 80
                && !geom::ends_sentence(&text)
                && !text.trim_end().ends_with([',', ';', ':'])
                && b.tag != Some(TagRole::Paragraph)
            {
                // Italic heading on its own line, one level below bold ones.
                b.kind = BlockKind::Heading(ITALIC_HEADING);
                b.confidence = 0.55;
                b.doubt = Some("italic short line at body size looks like a heading".into());
                continue;
            }
            b.kind = BlockKind::Body;
            if size >= body * 1.12 && !short {
                b.confidence = 0.6;
                b.doubt = Some("large text set as a long block (pull quote?)".into());
            }
        }
    }

    // Heading levels by size rank (IMP-19): distinct sizes, largest first.
    heading_sizes.sort_by(|a, b| b.total_cmp(a));
    let mut ranks: Vec<f32> = Vec::new();
    for s in heading_sizes {
        if ranks.last().is_none_or(|&r| r - s > r * 0.04 + 0.2) {
            ranks.push(s);
        }
    }
    let bold_level = pages
        .iter()
        .flat_map(|p| p.blocks.iter())
        .any(|b| b.kind == BlockKind::Heading(0) && b.g.size() < body * 1.12);
    for p in pages.iter_mut() {
        for b in p.blocks.iter_mut() {
            if b.kind == BlockKind::Heading(ITALIC_HEADING) {
                let level = ranks.len() + 1 + usize::from(bold_level);
                b.kind = BlockKind::Heading(level.clamp(1, 6) as u8);
                continue;
            }
            if b.kind != BlockKind::Heading(0) {
                continue;
            }
            let size = b.g.size();
            let level = if size >= body * 1.12 {
                ranks
                    .iter()
                    .position(|&r| (r - size).abs() <= r * 0.04 + 0.2)
                    .unwrap_or(ranks.len().saturating_sub(1))
                    + 1
            } else {
                ranks.len() + 1
            };
            b.kind = BlockKind::Heading(level.clamp(1, 6) as u8);
        }
    }

    // List levels: within each run of consecutive list items, rank marker indents.
    for p in pages.iter_mut() {
        let mut i = 0;
        while i < p.blocks.len() {
            if !matches!(p.blocks[i].kind, BlockKind::ListItem { .. }) || p.blocks[i].tag.is_some()
            {
                i += 1;
                continue;
            }
            let mut j = i;
            while j < p.blocks.len()
                && matches!(p.blocks[j].kind, BlockKind::ListItem { .. })
                && p.blocks[j].tag.is_none()
            {
                j += 1;
            }
            let mut xs: Vec<f32> = p.blocks[i..j].iter().map(|b| b.g.bb[0]).collect();
            xs.sort_by(|a, b| a.total_cmp(b));
            let mut levels: Vec<f32> = Vec::new();
            for x in xs {
                if levels.last().is_none_or(|&l| x - l > (0.8 * body).max(4.0)) {
                    levels.push(x);
                }
            }
            for b in &mut p.blocks[i..j] {
                let x = b.g.bb[0];
                let lvl = levels
                    .iter()
                    .rposition(|&l| x >= l - (0.8 * body).max(4.0))
                    .unwrap_or(0)
                    + 1;
                if let BlockKind::ListItem { ordered, .. } = b.kind {
                    b.kind = BlockKind::ListItem {
                        level: lvl.min(6) as u8,
                        ordered,
                    };
                }
            }
            i = j;
        }
    }

    // Footnotes: keep only those whose mark appears as a superscript in the body.
    for p in pages.iter_mut() {
        let sups: Vec<String> = p
            .blocks
            .iter()
            .filter(|b| b.kind != BlockKind::Footnote)
            .flat_map(|b| b.g.lines.iter().flat_map(|l| l.words.iter()))
            .filter(|w| w.sup)
            .map(|w| w.text.clone())
            .collect();
        for b in p.blocks.iter_mut() {
            if b.kind != BlockKind::Footnote {
                continue;
            }
            let mark = b.note_mark.clone().unwrap_or_default();
            if sups.contains(&mark) {
                b.confidence = 0.7;
                b.doubt = Some("footnote linked to its reference by number (best effort)".into());
            } else {
                b.kind = BlockKind::Body;
                b.note_mark = None;
                b.strip = 0;
                b.confidence = 0.5;
                b.doubt = Some("small text at the page foot: possible footnote".into());
            }
        }
    }
}

fn share(b: &ABlock, f: impl Fn(&Line) -> f32) -> f32 {
    let total: usize = b.g.lines.iter().map(|l| l.chars()).sum();
    if total == 0 {
        return 0.0;
    }
    b.g.lines
        .iter()
        .map(|l| f(l) * l.chars() as f32)
        .sum::<f32>()
        / total as f32
}

/// Warnings about content the importer does not bring across (IMP-16).
pub fn page_warnings(a: &mut Analysis<'_>) {
    let mut vector_pages = Vec::new();
    for p in &a.pages {
        let text_blocks = p
            .blocks
            .iter()
            .filter(|b| b.g.content == Content::Text)
            .count();
        if p.path_segments > 400 || (p.path_segments > 150 && text_blocks < 3) {
            vector_pages.push(p.number);
        }
    }
    if !vector_pages.is_empty() {
        a.warnings.push(format!(
            "Vector artwork on page(s) {} was not imported (only raster images are)",
            list(&vector_pages)
        ));
    }
}

pub fn list(pages: &[u32]) -> String {
    let shown: Vec<String> = pages.iter().take(12).map(|n| n.to_string()).collect();
    let mut s = shown.join(", ");
    if pages.len() > 12 {
        s.push_str(&format!(" and {} more", pages.len() - 12));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_markers() {
        let m = |s| list_marker(s);
        assert_eq!(m("• one").map(|m| m.ordered), Some(false));
        assert_eq!(m("- one").map(|m| m.chars), Some(1));
        assert_eq!(m("1. one").and_then(|m| m.start), Some(1));
        assert_eq!(m("12) one").and_then(|m| m.start), Some(12));
        assert_eq!(m("a. one").and_then(|m| m.start), Some(1));
        assert_eq!(m("(iv) one").and_then(|m| m.start), Some(4));
        assert_eq!(m("(1) one").map(|m| m.chars), Some(3));
        assert!(m("A. Smith wrote").is_none());
        assert!(m("1990. A year").is_none());
        assert!(m("-5 degrees").is_none());
        assert!(m("- 5 degrees").is_none());
        assert!(m("Plain text").is_none());
        assert!(m("•").is_none());
    }

    #[test]
    fn folios_and_keys() {
        assert!(is_page_number("12"));
        assert!(is_page_number("- 12 -"));
        assert!(is_page_number("Page 3"));
        assert!(is_page_number("3 of 40"));
        assert!(is_page_number("xii"));
        assert!(!is_page_number("Chapter 3"));
        assert_eq!(furniture_key("Chapter 12 ·  Page 7"), "chapter # · page #");
    }

    #[test]
    fn captions() {
        assert!(caption_like("Figure 3: A cat"));
        assert!(caption_like("Fig. 2. Results"));
        assert!(caption_like("Table IV Summary"));
        assert!(!caption_like("figure 3 shows"));
        assert!(!caption_like("Tablets are"));
    }
}
