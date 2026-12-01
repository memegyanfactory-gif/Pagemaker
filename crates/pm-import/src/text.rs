//! Plain-text reader (IMP-12): encoding detection, paragraphs from blank lines
//! and hard-wrapped lines, typed lists and heading-like lines (flagged).

use pm_model::doc::{Role, Run, StyleSheet};
use pm_model::import::{ImportError, Imported, SourceKind};
use pm_model::page::PageSetup;

use crate::common::{block, fix_list_starts, prov, typed_marker, Out};

fn utf16_guess(b: &[u8]) -> Option<&'static encoding_rs::Encoding> {
    if b.len() < 4 {
        return None;
    }
    let n = b.len().min(4096) / 2 * 2;
    let (mut even0, mut odd0) = (0usize, 0usize);
    for (i, &c) in b[..n].iter().enumerate() {
        if c == 0 {
            if i % 2 == 0 {
                even0 += 1;
            } else {
                odd0 += 1;
            }
        }
    }
    let half = n / 2;
    if odd0 * 10 > half * 3 && even0 * 10 < half {
        Some(encoding_rs::UTF_16LE)
    } else if even0 * 10 > half * 3 && odd0 * 10 < half {
        Some(encoding_rs::UTF_16BE)
    } else {
        None
    }
}

/// Decode text: BOMs (UTF-8, UTF-16LE/BE), else valid UTF-8, else BOM-less
/// UTF-16 by its zero bytes, else Windows-1252. Returns the encoding name.
pub(crate) fn decode(b: &[u8]) -> (String, &'static str) {
    if let Some(rest) = b.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return (String::from_utf8_lossy(rest).into_owned(), "UTF-8");
    }
    if let Some(rest) = b.strip_prefix(&[0xFF, 0xFE]) {
        let s = encoding_rs::UTF_16LE.decode_without_bom_handling(rest).0;
        return (s.into_owned(), "UTF-16LE");
    }
    if let Some(rest) = b.strip_prefix(&[0xFE, 0xFF]) {
        let s = encoding_rs::UTF_16BE.decode_without_bom_handling(rest).0;
        return (s.into_owned(), "UTF-16BE");
    }
    if let Ok(s) = std::str::from_utf8(b) {
        return (s.to_string(), "UTF-8");
    }
    if let Some(enc) = utf16_guess(b) {
        let s = enc.decode_without_bom_handling(b).0;
        return (s.into_owned(), enc.name());
    }
    let s = encoding_rs::WINDOWS_1252.decode_without_bom_handling(b).0;
    (s.into_owned(), "Windows-1252")
}

/// Is this plausibly a text file (no binary noise)?
pub(crate) fn looks_like_text(b: &[u8]) -> bool {
    if b.starts_with(&[0xFF, 0xFE]) || b.starts_with(&[0xFE, 0xFF]) {
        return true;
    }
    let head = &b[..b.len().min(8192)];
    if head.contains(&0) {
        return utf16_guess(head).is_some();
    }
    let ctrl = head
        .iter()
        .filter(|&&c| c < 0x20 && !matches!(c, b'\t' | b'\n' | b'\r' | 0x0c | 0x1b))
        .count();
    ctrl * 20 <= head.len().max(1)
}

/// Text normalised to `\n` line ends, without stray control characters.
fn normalise(s: &str) -> String {
    let s = s.replace("\r\n", "\n").replace('\r', "\n");
    s.chars()
        .filter(|&c| c == '\n' || c == '\t' || c == '\x0c' || !c.is_control())
        .collect::<String>()
        .replace('\x0c', "\n\x0c\n")
}

fn indent_of(line: &str) -> usize {
    line.chars()
        .take_while(|c| c.is_whitespace())
        .map(|c| if c == '\t' { 4 } else { 1 })
        .sum()
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum HeadKind {
    Part,
    Chapter,
    Caps,
    Underlined(u8),
}

fn heading_kind(line: &str) -> Option<HeadKind> {
    let t = line.trim();
    let letters = t.chars().filter(|c| c.is_alphabetic()).count();
    if letters < 2 || t.chars().count() > 70 || t.split_whitespace().count() > 10 {
        return None;
    }
    let lower = t.to_lowercase();
    let first = lower.split_whitespace().next().unwrap_or("");
    let words = t.split_whitespace().count();
    if matches!(first, "part" | "book") && (2..=6).contains(&words) {
        return Some(HeadKind::Part);
    }
    if (matches!(first, "chapter" | "appendix") && (2..=8).contains(&words))
        || (matches!(
            first.trim_end_matches(|c: char| !c.is_alphanumeric()),
            "prologue" | "epilogue" | "preface" | "foreword" | "afterword" | "introduction"
        ) && words <= 4)
    {
        return Some(HeadKind::Chapter);
    }
    if letters >= 3 && !t.chars().any(|c| c.is_lowercase()) && !t.ends_with([',', ';']) {
        return Some(HeadKind::Caps);
    }
    None
}

fn underline_level(line: &str) -> Option<u8> {
    let t = line.trim();
    if t.len() < 3 {
        return None;
    }
    if t.chars().all(|c| c == '=') {
        Some(1)
    } else if t.chars().all(|c| c == '-') {
        Some(2)
    } else {
        None
    }
}

enum Piece {
    Para(String),
    Item {
        text: String,
        indent: usize,
        ordered: bool,
        value: Option<u32>,
    },
    Heading(String, HeadKind),
    PageBreak,
}

/// Append a wrapped line to a paragraph being built.
fn join_line(buf: &mut String, line: &str) {
    let l = line.trim();
    if l.is_empty() {
        return;
    }
    if buf.is_empty() {
        buf.push_str(l);
        return;
    }
    // "well-" + "known": keep the hyphen and do not add a space.
    let hyphen_join = buf.ends_with('-')
        && buf.chars().rev().nth(1).is_some_and(|c| c.is_alphabetic())
        && l.chars().next().is_some_and(|c| c.is_lowercase());
    if !hyphen_join {
        buf.push(' ');
    }
    buf.push_str(l);
}

pub(crate) fn import(
    bytes: &[u8],
    file_name: &str,
    setup: PageSetup,
    styles: StyleSheet,
) -> Result<Imported, ImportError> {
    let (raw, enc) = decode(bytes);
    let mut out = Out::new(setup, styles, file_name);
    if enc != "UTF-8" {
        out.warn(format!("text decoded as {enc}"));
    }
    let src = normalise(&raw);
    let lines: Vec<&str> = src.split('\n').collect();

    // Typical line length decides whether lines are hard-wrapped.
    let mut lens: Vec<usize> = lines
        .iter()
        .map(|l| l.trim_end().chars().count())
        .filter(|&n| n > 0)
        .collect();
    lens.sort_unstable();
    let typical = if lens.is_empty() {
        0
    } else {
        lens[(lens.len() * 4 / 5).min(lens.len() - 1)]
    };
    let wrapped = typical > 0 && typical <= 100;
    let short = (typical as f64 * 0.8) as usize;

    // Chunks of consecutive non-blank lines.
    let mut pieces: Vec<Piece> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if lines[i].trim().is_empty() {
            i += 1;
            continue;
        }
        let start = i;
        while i < lines.len() && !lines[i].trim().is_empty() && lines[i] != "\x0c" {
            i += 1;
        }
        if i == start {
            // A form feed.
            pieces.push(Piece::PageBreak);
            i += 1;
            continue;
        }
        let chunk = &lines[start..i];
        if chunk.len() == 1 && typed_marker(chunk[0].trim()).is_none() {
            if let Some(k) = heading_kind(chunk[0]) {
                pieces.push(Piece::Heading(chunk[0].trim().to_string(), k));
                continue;
            }
        }
        if chunk.len() == 2 {
            if let Some(l) = underline_level(chunk[1]) {
                if chunk[0].trim().chars().count() <= 80 {
                    pieces.push(Piece::Heading(
                        chunk[0].trim().to_string(),
                        HeadKind::Underlined(l),
                    ));
                    continue;
                }
            }
        }
        let mut cur: Option<Piece> = None;
        let mut prev_len = usize::MAX;
        let mut prev_indent = 0usize;
        for line in chunk {
            let indent = indent_of(line);
            let t = line.trim();
            let len = line.trim_end().chars().count();
            if let Some(m) = typed_marker(t) {
                if let Some(p) = cur.take() {
                    pieces.push(p);
                }
                cur = Some(Piece::Item {
                    text: t[m.len..].trim().to_string(),
                    indent,
                    ordered: m.ordered,
                    value: m.value,
                });
            } else {
                let continues = match &mut cur {
                    None => false,
                    Some(Piece::Item {
                        indent: item_indent,
                        ..
                    }) => wrapped || indent > *item_indent,
                    Some(_) => {
                        wrapped && !(indent > 0 && (prev_len < short || indent > prev_indent))
                    }
                };
                if continues {
                    if let Some(Piece::Para(buf) | Piece::Item { text: buf, .. }) = &mut cur {
                        join_line(buf, t);
                    }
                } else {
                    if let Some(p) = cur.take() {
                        pieces.push(p);
                    }
                    cur = Some(Piece::Para(t.to_string()));
                }
            }
            prev_len = len;
            prev_indent = indent;
        }
        if let Some(p) = cur.take() {
            pieces.push(p);
        }
    }

    // Heading levels: Part > Chapter > capitals.
    let has = |k: HeadKind| {
        pieces
            .iter()
            .any(|p| matches!(p, Piece::Heading(_, x) if *x == k))
    };
    let part = has(HeadKind::Part);
    let chapter = has(HeadKind::Chapter);
    let chapter_level = if part { 2 } else { 1 };
    // Underlined headings (`===` level 1, `---` level 2) are explicit markup:
    // a capitals line ranks below the deepest of them.
    let deepest_underline = pieces
        .iter()
        .filter_map(|p| match p {
            Piece::Heading(_, HeadKind::Underlined(l)) => Some(*l),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    let caps_level = if part || chapter {
        chapter_level + 1
    } else {
        1
    }
    .max(deepest_underline + 1)
    .min(6);

    let mut blocks = Vec::new();
    let mut values = Vec::new();
    let mut flags = Vec::new();
    let mut stack: Vec<usize> = Vec::new();
    for p in pieces {
        match p {
            Piece::Para(t) => {
                stack.clear();
                blocks.push(block(
                    Role::Paragraph,
                    vec![Run::plain(t)],
                    prov("rules", None, 0.8),
                ));
                values.push(None);
            }
            Piece::PageBreak => {
                stack.clear();
                blocks.push(block(Role::PageBreak, Vec::new(), prov("rules", None, 1.0)));
                values.push(None);
            }
            Piece::Heading(t, k) => {
                stack.clear();
                let (level, why) = match k {
                    HeadKind::Part => (1, "\"Part\" line on its own looks like a heading"),
                    HeadKind::Chapter => (
                        chapter_level,
                        "\"Chapter\"-style line on its own looks like a heading",
                    ),
                    HeadKind::Caps => (
                        caps_level,
                        "line in capitals on its own looks like a heading",
                    ),
                    HeadKind::Underlined(l) => (l, "underlined line looks like a heading"),
                };
                flags.push((blocks.len(), why.to_string()));
                blocks.push(block(
                    Role::Heading(level),
                    vec![Run::plain(t)],
                    prov("rules", None, 0.6),
                ));
                values.push(None);
            }
            Piece::Item {
                text,
                indent,
                ordered,
                value,
            } => {
                while stack.last().is_some_and(|&s| s > indent) {
                    stack.pop();
                }
                if stack.last().is_none_or(|&s| s < indent) {
                    stack.push(indent);
                }
                let level = stack.len().clamp(1, 9) as u8;
                flags.push((
                    blocks.len(),
                    "typed list marker turned into a list item".into(),
                ));
                blocks.push(block(
                    Role::ListItem { level, ordered },
                    vec![Run::plain(text)],
                    prov("rules", None, 0.7),
                ));
                values.push(value);
            }
        }
    }
    while blocks.last().is_some_and(|b| b.role == Role::PageBreak) {
        blocks.pop();
        values.pop();
    }
    fix_list_starts(&mut blocks, &values);
    for b in blocks {
        out.push(b);
    }
    out.flags.extend(flags);
    Ok(out.finish(SourceKind::Text, file_name))
}
