//! Minimal HTML reader: a tolerant tag scanner (no DOM, no dependencies) for
//! h1–h6, p, lists, blockquote, pre, tables, inline emphasis, links and images.
//! Full HTML/EPUB import is IMP-39.

use std::mem::take;
use std::path::Path;

use pm_model::doc::{Block, BlockId, Emphasis, Role, Run, StyleSheet, Table, TableCell, TableRow};
use pm_model::import::{ImportError, Imported, SourceKind};
use pm_model::page::PageSetup;

use crate::common::{
    add_image, block, figure_block, fix_list_starts, has_content, natural_fraction, prov, push_run,
    trim_runs, Out,
};

fn named_entity(name: &str) -> Option<&'static str> {
    Some(match name {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "nbsp" => "\u{a0}",
        "shy" => "\u{ad}",
        "mdash" => "—",
        "ndash" => "–",
        "hellip" => "…",
        "lsquo" => "‘",
        "rsquo" => "’",
        "ldquo" => "“",
        "rdquo" => "”",
        "laquo" => "«",
        "raquo" => "»",
        "bull" => "•",
        "middot" => "·",
        "copy" => "©",
        "reg" => "®",
        "trade" => "™",
        "deg" => "°",
        "times" => "×",
        "eacute" => "é",
        "egrave" => "è",
        "aacute" => "á",
        "agrave" => "à",
        "uuml" => "ü",
        "ouml" => "ö",
        "auml" => "ä",
        "szlig" => "ß",
        "ccedil" => "ç",
        "euro" => "€",
        "pound" => "£",
        "sect" => "§",
        "para" => "¶",
        _ => return None,
    })
}

/// Decode character references; unknown ones are kept literally.
pub(crate) fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest[1..].find(';').map(|e| e + 1).filter(|&e| e <= 12);
        let decoded = end.and_then(|e| {
            let name = &rest[1..e];
            if let Some(num) = name.strip_prefix('#') {
                let v = match num.strip_prefix(['x', 'X']) {
                    Some(h) => u32::from_str_radix(h, 16).ok(),
                    None => num.parse::<u32>().ok(),
                };
                v.and_then(char::from_u32).map(|c| (c.to_string(), e))
            } else {
                named_entity(name).map(|t| (t.to_string(), e))
            }
        });
        match decoded {
            Some((t, e)) => {
                out.push_str(&t);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[derive(Debug)]
enum Tok {
    Text(String),
    Open(String, Vec<(String, String)>),
    Close(String),
}

/// Split HTML into text and tags, tolerating junk. Script and style bodies are dropped.
fn tokenize(s: &str) -> Vec<Tok> {
    let mut toks = Vec::new();
    let b = s.as_bytes();
    let mut i = 0;
    let mut text_start = 0;
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let next = b.get(i + 1).copied().unwrap_or(0);
        if s[i..].starts_with("<!--") {
            if text_start < i {
                toks.push(Tok::Text(s[text_start..i].to_string()));
            }
            i = s[i + 4..].find("-->").map_or(b.len(), |e| i + 4 + e + 3);
            text_start = i;
            continue;
        }
        if next == b'!' || next == b'?' {
            if text_start < i {
                toks.push(Tok::Text(s[text_start..i].to_string()));
            }
            i = s[i..].find('>').map_or(b.len(), |e| i + e + 1);
            text_start = i;
            continue;
        }
        if !(next.is_ascii_alphabetic() || next == b'/') {
            i += 1;
            continue;
        }
        if text_start < i {
            toks.push(Tok::Text(s[text_start..i].to_string()));
        }
        // Find the end of the tag, respecting quotes.
        let mut j = i + 1;
        let mut quote = 0u8;
        while j < b.len() {
            let c = b[j];
            if quote != 0 {
                if c == quote {
                    quote = 0;
                }
            } else if c == b'"' || c == b'\'' {
                quote = c;
            } else if c == b'>' {
                break;
            }
            j += 1;
        }
        let inner = &s[i + 1..j.min(b.len())];
        i = (j + 1).min(b.len());
        text_start = i;
        if let Some(name) = inner.strip_prefix('/') {
            let n = name
                .trim()
                .split(|c: char| c.is_whitespace())
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            toks.push(Tok::Close(n));
            continue;
        }
        let inner = inner.trim_end_matches('/');
        let name_end = inner
            .find(|c: char| c.is_whitespace())
            .unwrap_or(inner.len());
        let name = inner[..name_end].to_ascii_lowercase();
        let attrs = parse_attrs(&inner[name_end..]);
        if name == "script" || name == "style" {
            let close = format!("</{name}");
            let lower = s[i..].to_ascii_lowercase();
            i = lower.find(&close).map_or(b.len(), |e| {
                let k = i + e;
                s[k..].find('>').map_or(b.len(), |g| k + g + 1)
            });
            text_start = i;
            continue;
        }
        toks.push(Tok::Open(name, attrs));
    }
    if text_start < b.len() {
        toks.push(Tok::Text(s[text_start..].to_string()));
    }
    toks
}

fn parse_attrs(s: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = s.trim();
    while !rest.is_empty() {
        let key_end = rest
            .find(|c: char| c == '=' || c.is_whitespace())
            .unwrap_or(rest.len());
        let key = rest[..key_end].to_ascii_lowercase();
        rest = rest[key_end..].trim_start();
        let mut val = String::new();
        if let Some(r) = rest.strip_prefix('=') {
            let r = r.trim_start();
            if let Some(q) = r.chars().next().filter(|c| *c == '"' || *c == '\'') {
                let body = &r[1..];
                let end = body.find(q).unwrap_or(body.len());
                val = body[..end].to_string();
                rest = body.get(end + 1..).unwrap_or("");
            } else {
                let end = r.find(char::is_whitespace).unwrap_or(r.len());
                val = r[..end].to_string();
                rest = &r[end..];
            }
        }
        if !key.is_empty() {
            out.push((key, decode_entities(&val)));
        }
        rest = rest.trim_start();
        if key_end == 0 && !rest.is_empty() {
            // Junk character; skip it.
            let mut c = rest.chars();
            c.next();
            rest = c.as_str();
        }
    }
    out
}

fn attr<'a>(attrs: &'a [(String, String)], k: &str) -> Option<&'a str> {
    attrs.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
}

struct ListCtx {
    ordered: bool,
    next: u32,
    in_li: bool,
}

struct TableB {
    rows: Vec<TableRow>,
    cells: Vec<TableCell>,
    row_header: bool,
    in_head: bool,
    in_cell: bool,
}

#[derive(Default)]
struct Fmt {
    bold: u32,
    italic: u32,
    underline: u32,
    strike: u32,
    sup: u32,
    sub: u32,
    code: u32,
}

struct H<'b> {
    out: Out,
    base_dir: Option<&'b Path>,
    blocks: Vec<Block>,
    values: Vec<Option<u32>>,
    runs: Vec<Run>,
    fmt: Fmt,
    links: Vec<Option<String>>,
    heading: Option<u8>,
    quote: u32,
    pre: u32,
    lists: Vec<ListCtx>,
    table: Option<TableB>,
    in_head: bool,
    in_title: bool,
    title: String,
    /// colspan / rowspan of the open cell.
    cell_spans: (u16, u16),
}

impl<'b> H<'b> {
    fn text(&mut self, raw: &str) {
        if self.in_title {
            self.title.push_str(&decode_entities(raw));
            return;
        }
        if self.in_head {
            return;
        }
        let t = decode_entities(raw);
        let t = if self.pre > 0 {
            t
        } else {
            let mut s = String::with_capacity(t.len());
            let mut ws = false;
            for c in t.chars() {
                if c.is_whitespace() && c != '\u{a0}' {
                    ws = true;
                } else {
                    if ws {
                        s.push(' ');
                    }
                    ws = false;
                    s.push(c);
                }
            }
            if ws {
                s.push(' ');
            }
            s
        };
        if t.is_empty() {
            return;
        }
        let f = &self.fmt;
        let run = Run {
            text: t,
            emphasis: Emphasis {
                bold: f.bold > 0,
                italic: f.italic > 0,
                underline: f.underline > 0,
                strike: f.strike > 0,
                superscript: f.sup > 0,
                subscript: f.sub > 0,
                code: f.code > 0 && self.pre == 0,
                ..Emphasis::default()
            },
            link: self.links.iter().rev().find_map(|l| l.clone()),
            ..Run::default()
        };
        push_run(&mut self.runs, run);
    }

    fn flush(&mut self) {
        if self.table.as_ref().is_some_and(|t| t.in_cell) {
            push_run(&mut self.runs, Run::plain(" "));
            return;
        }
        let mut runs = take(&mut self.runs);
        if self.pre == 0 {
            trim_runs(&mut runs);
        } else {
            while runs.last().is_some_and(|r| r.text.ends_with('\n')) {
                let r = runs.last_mut().expect("run");
                r.text.pop();
                if r.text.is_empty() {
                    runs.pop();
                }
            }
        }
        if !has_content(&runs) {
            return;
        }
        let mut value = None;
        let role = if let Some(l) = self.heading {
            Role::Heading(l)
        } else if self.pre > 0 {
            Role::Code
        } else if let Some(l) = self.lists.last_mut().filter(|l| l.in_li) {
            if l.ordered {
                value = Some(l.next);
                l.next += 1;
            }
            // Later paragraphs of the same item are plain paragraphs.
            l.in_li = false;
            Role::ListItem {
                level: self.lists.len().clamp(1, 9) as u8,
                ordered: self.lists.last().is_some_and(|l| l.ordered),
            }
        } else if self.quote > 0 {
            Role::BlockQuote
        } else {
            Role::Paragraph
        };
        self.blocks
            .push(block(role, runs, prov("html", None, 0.95)));
        self.values.push(value);
    }

    fn image(&mut self, attrs: &[(String, String)]) {
        let src = attr(attrs, "src").unwrap_or_default().to_string();
        let alt = attr(attrs, "alt").unwrap_or_default().to_string();
        let local = !(src.contains("://") || src.starts_with("data:") || src.is_empty());
        let bytes = if local {
            self.base_dir
                .and_then(|d| std::fs::read(d.join(src.replace("%20", " "))).ok())
                .filter(|b| imagesize::blob_size(b).is_ok())
        } else {
            None
        };
        match bytes {
            Some(b) if self.table.is_none() => {
                self.flush();
                let (asset, w, _h, warn) = add_image(&mut self.out.doc, &src, b);
                if let Some(w) = warn {
                    self.out.warn(w);
                }
                let width = natural_fraction(w, &self.out.doc.setup);
                self.blocks
                    .push(figure_block(asset, alt, width, prov("html", None, 1.0)));
                self.values.push(None);
            }
            _ => {
                if !src.is_empty() {
                    self.out.warn(format!("image not found: {src}"));
                }
                if !alt.is_empty() {
                    self.text(&alt);
                }
            }
        }
    }

    fn open(&mut self, name: &str, attrs: &[(String, String)]) {
        match name {
            "head" => self.in_head = true,
            "title" => self.in_title = true,
            "body" => self.in_head = false,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush();
                self.heading = name[1..].parse().ok();
            }
            "p" | "div" | "section" | "article" | "header" | "footer" | "main" | "aside"
            | "nav" | "figure" | "figcaption" | "dt" | "dd" | "address" | "center" | "hr"
            | "dl" => self.flush(),
            "br" => self.text_raw("\n"),
            "blockquote" => {
                self.flush();
                self.quote += 1;
            }
            "pre" => {
                self.flush();
                self.pre += 1;
            }
            "ul" | "ol" => {
                self.flush();
                let start = attr(attrs, "start")
                    .and_then(|s| s.trim().parse().ok())
                    .unwrap_or(1);
                self.lists.push(ListCtx {
                    ordered: name == "ol",
                    next: start,
                    in_li: false,
                });
            }
            "li" => {
                self.flush();
                if let Some(l) = self.lists.last_mut() {
                    if let Some(v) = attr(attrs, "value").and_then(|s| s.trim().parse().ok()) {
                        l.next = v;
                    }
                    l.in_li = true;
                }
            }
            "table" => {
                self.flush();
                if self.table.is_none() {
                    self.table = Some(TableB {
                        rows: Vec::new(),
                        cells: Vec::new(),
                        row_header: true,
                        in_head: false,
                        in_cell: false,
                    });
                }
            }
            "thead" => {
                if let Some(t) = &mut self.table {
                    t.in_head = true;
                }
            }
            "tr" => {
                self.close_row();
                if let Some(t) = &mut self.table {
                    t.row_header = true;
                }
            }
            "td" | "th" => {
                self.close_cell();
                if let Some(t) = &mut self.table {
                    t.in_cell = true;
                    if name == "td" && !t.in_head {
                        t.row_header = false;
                    }
                }
                self.runs.clear();
                self.cell_spans = (
                    attr(attrs, "colspan")
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(1u16)
                        .clamp(1, 1000),
                    attr(attrs, "rowspan")
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(1u16)
                        .clamp(1, 1000),
                );
            }
            "strong" | "b" => self.fmt.bold += 1,
            "em" | "i" | "cite" | "var" | "dfn" => self.fmt.italic += 1,
            "u" | "ins" => self.fmt.underline += 1,
            "s" | "strike" | "del" => self.fmt.strike += 1,
            "sup" => self.fmt.sup += 1,
            "sub" => self.fmt.sub += 1,
            "code" | "kbd" | "samp" | "tt" => self.fmt.code += 1,
            "a" => self.links.push(
                attr(attrs, "href")
                    .map(str::to_string)
                    .filter(|h| !h.is_empty()),
            ),
            "img" => self.image(attrs),
            _ => {}
        }
    }

    fn text_raw(&mut self, t: &str) {
        if !self.in_head {
            push_run(&mut self.runs, Run::plain(t));
        }
    }

    fn close_cell(&mut self) {
        let Some(t) = &mut self.table else { return };
        if !t.in_cell {
            return;
        }
        t.in_cell = false;
        let mut runs = take(&mut self.runs);
        trim_runs(&mut runs);
        let mut cell = TableCell::runs(runs);
        cell.colspan = self.cell_spans.0;
        cell.rowspan = self.cell_spans.1;
        t.cells.push(cell);
    }

    fn close_row(&mut self) {
        self.close_cell();
        if let Some(t) = &mut self.table {
            if !t.cells.is_empty() {
                let cells = take(&mut t.cells);
                t.rows.push(TableRow {
                    cells,
                    header: t.row_header,
                });
            }
        }
    }

    fn close(&mut self, name: &str) {
        match name {
            "head" => self.in_head = false,
            "title" => self.in_title = false,
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush();
                self.heading = None;
            }
            "p" | "div" | "section" | "article" | "header" | "footer" | "main" | "aside"
            | "nav" | "figure" | "figcaption" | "dt" | "dd" | "address" | "center" | "dl" => {
                self.flush()
            }
            "blockquote" => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
            }
            "pre" => {
                self.flush();
                self.pre = self.pre.saturating_sub(1);
            }
            "ul" | "ol" => {
                self.flush();
                self.lists.pop();
            }
            "li" => {
                self.flush();
                if let Some(l) = self.lists.last_mut() {
                    l.in_li = false;
                }
            }
            "td" | "th" => self.close_cell(),
            "tr" => self.close_row(),
            "thead" => {
                self.close_row();
                if let Some(t) = &mut self.table {
                    t.in_head = false;
                }
            }
            "table" => {
                self.close_row();
                if let Some(t) = self.table.take() {
                    if !t.rows.is_empty() {
                        // Only a leading run of all-<th> rows counts as header.
                        let mut rows = t.rows;
                        let mut leading = true;
                        for r in &mut rows {
                            leading &= r.header;
                            r.header = leading;
                        }
                        let mut b = Block::new(BlockId(0), Role::Table, Vec::new());
                        b.prov = prov("html", None, 1.0);
                        b.table = Some(Box::new(Table {
                            rows,
                            col_widths: Vec::new(),
                        }));
                        self.blocks.push(b);
                        self.values.push(None);
                    }
                }
            }
            "strong" | "b" => self.fmt.bold = self.fmt.bold.saturating_sub(1),
            "em" | "i" | "cite" | "var" | "dfn" => {
                self.fmt.italic = self.fmt.italic.saturating_sub(1)
            }
            "u" | "ins" => self.fmt.underline = self.fmt.underline.saturating_sub(1),
            "s" | "strike" | "del" => self.fmt.strike = self.fmt.strike.saturating_sub(1),
            "sup" => self.fmt.sup = self.fmt.sup.saturating_sub(1),
            "sub" => self.fmt.sub = self.fmt.sub.saturating_sub(1),
            "code" | "kbd" | "samp" | "tt" => self.fmt.code = self.fmt.code.saturating_sub(1),
            "a" => {
                self.links.pop();
            }
            _ => {}
        }
    }
}

pub(crate) fn import(
    bytes: &[u8],
    file_name: &str,
    setup: PageSetup,
    styles: StyleSheet,
    base_dir: Option<&Path>,
) -> Result<Imported, ImportError> {
    let (src, enc) = crate::text::decode(bytes);
    let mut out = Out::new(setup, styles, file_name);
    if enc != "UTF-8" {
        out.warn(format!("text decoded as {enc}"));
    }
    let mut h = H {
        out,
        base_dir,
        blocks: Vec::new(),
        values: Vec::new(),
        runs: Vec::new(),
        fmt: Fmt::default(),
        links: Vec::new(),
        heading: None,
        quote: 0,
        pre: 0,
        lists: Vec::new(),
        table: None,
        in_head: false,
        in_title: false,
        title: String::new(),
        cell_spans: (1, 1),
    };
    for tok in tokenize(&src) {
        match tok {
            Tok::Text(t) => h.text(&t),
            Tok::Open(n, a) => h.open(&n, &a),
            Tok::Close(n) => h.close(&n),
        }
    }
    h.close("table");
    if let Some(t) = &mut h.table {
        t.in_cell = false;
    }
    h.in_title = false;
    h.in_head = false;
    h.flush();
    let title = h.title.trim().to_string();
    let mut blocks = take(&mut h.blocks);
    fix_list_starts(&mut blocks, &h.values);
    let mut out = h.out;
    if !title.is_empty() {
        out.doc.meta.title = title;
    }
    for b in blocks {
        out.push(b);
    }
    Ok(out.finish(SourceKind::Html, file_name))
}
