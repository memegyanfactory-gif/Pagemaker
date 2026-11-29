//! OpenDocument Text reader: `content.xml` headings (outline level), paragraphs,
//! nested lists, tables with spans, notes, images and text boxes; character
//! formatting from automatic styles; headers/footers from `styles.xml`.

use std::collections::HashMap;
use std::mem::take;

use pm_model::doc::{
    AssetId, Block, BlockId, Emphasis, NoteKind, Role, Run, StyleSheet, Table, TableCell, TableRow,
};
use pm_model::import::{ImportError, Imported, SourceKind};
use pm_model::page::PageSetup;

use crate::common::{
    add_image, block, column_width, fail, figure_block, fix_list_starts, has_content,
    natural_fraction, prov, push_run, resolve_path, trim_runs, Out, Package, Res,
};
use crate::xml::{Ev, Tag, Xml};

pub(crate) fn is_odt(pkg: &mut Package) -> bool {
    if !pkg.has("content.xml") {
        return false;
    }
    match pkg.read("mimetype") {
        Ok(Some(m)) => m.starts_with(b"application/vnd.oasis.opendocument.text"),
        _ => true,
    }
}

#[derive(Debug, Clone, Default)]
struct OStyle {
    parent: Option<String>,
    display: Option<String>,
    bold: Option<bool>,
    italic: Option<bool>,
    underline: Option<bool>,
    strike: Option<bool>,
    sup: Option<bool>,
    sub: Option<bool>,
    small_caps: Option<bool>,
}

#[derive(Debug, Clone, Copy)]
struct ListLevel {
    ordered: bool,
    start: u32,
}

#[derive(Default)]
struct Styles {
    styles: HashMap<String, OStyle>,
    lists: HashMap<String, HashMap<u8, ListLevel>>,
    text_width_pt: Option<f64>,
}

/// ODF length ("6.5in", "16.51cm", "12pt") in points.
fn length_pt(v: &str) -> Option<f64> {
    let v = v.trim();
    let end = v
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .unwrap_or(v.len());
    let n: f64 = v[..end].parse().ok()?;
    Some(match &v[end..] {
        "in" => n * 72.0,
        "cm" => n * 72.0 / 2.54,
        "mm" => n * 72.0 / 25.4,
        "pc" => n * 12.0,
        "px" => n * 0.75,
        _ => n,
    })
}

impl Styles {
    /// Read styles (named and automatic), list styles and the page layout from
    /// `styles.xml` or the style section of `content.xml`, stopping at the body.
    fn read(&mut self, x: &mut Xml, stop_at_body: bool) -> Res<()> {
        let mut cur: Option<(String, OStyle)> = None;
        let mut list: Option<(String, HashMap<u8, ListLevel>)> = None;
        loop {
            match x.next()? {
                Ev::Eof => return Ok(()),
                Ev::Start(t) => match t.name.as_str() {
                    "office:body" if stop_at_body => return Ok(()),
                    "office:master-styles" | "office:body" => x.skip()?,
                    "style:style" => {
                        let name = t.attr("style:name").unwrap_or_default().to_string();
                        cur = Some((
                            name,
                            OStyle {
                                parent: t.attr("style:parent-style-name").map(str::to_string),
                                display: t.attr("style:display-name").map(str::to_string),
                                ..OStyle::default()
                            },
                        ));
                    }
                    "style:text-properties" => {
                        if let Some((_, s)) = &mut cur {
                            text_props(&t, s);
                        }
                    }
                    "text:list-style" => {
                        let name = t.attr("style:name").unwrap_or_default().to_string();
                        list = Some((name, HashMap::new()));
                    }
                    "text:list-level-style-number"
                    | "text:list-level-style-bullet"
                    | "text:list-level-style-image" => {
                        if let Some((_, l)) = &mut list {
                            let level = t.int("text:level").unwrap_or(1).clamp(1, 10) as u8;
                            let ordered = t.name == "text:list-level-style-number"
                                && t.attr("style:num-format").is_none_or(|f| !f.is_empty());
                            let start =
                                t.int("text:start-value").unwrap_or(1).clamp(0, 1_000_000) as u32;
                            l.insert(level, ListLevel { ordered, start });
                        }
                    }
                    "style:page-layout-properties" if self.text_width_pt.is_none() => {
                        let w = t.attr("fo:page-width").and_then(length_pt);
                        let l = t.attr("fo:margin-left").and_then(length_pt).unwrap_or(0.0);
                        let r = t.attr("fo:margin-right").and_then(length_pt).unwrap_or(0.0);
                        if let Some(w) = w {
                            if w - l - r > 10.0 {
                                self.text_width_pt = Some(w - l - r);
                            }
                        }
                    }
                    _ => {}
                },
                Ev::End(n) => match n.as_str() {
                    "style:style" => {
                        if let Some((n, s)) = cur.take() {
                            self.styles.insert(n, s);
                        }
                    }
                    "text:list-style" => {
                        if let Some((n, l)) = list.take() {
                            self.lists.insert(n, l);
                        }
                    }
                    _ => {}
                },
                Ev::Text(_) => {}
            }
        }
    }

    /// Character formatting of a style after its parent chain.
    fn emphasis(&self, name: &str, base: Emphasis) -> Emphasis {
        let mut chain = Vec::new();
        let mut cur = Some(name.to_string());
        while let Some(c) = cur {
            if chain.len() > 16 {
                break;
            }
            let Some(s) = self.styles.get(&c) else { break };
            chain.push(s);
            cur = s.parent.clone();
        }
        let mut e = base;
        for s in chain.iter().rev() {
            if let Some(v) = s.bold {
                e.bold = v;
            }
            if let Some(v) = s.italic {
                e.italic = v;
            }
            if let Some(v) = s.underline {
                e.underline = v;
            }
            if let Some(v) = s.strike {
                e.strike = v;
            }
            if let Some(v) = s.sup {
                e.superscript = v;
            }
            if let Some(v) = s.sub {
                e.subscript = v;
            }
            if let Some(v) = s.small_caps {
                e.small_caps = v;
            }
        }
        e
    }

    /// Display names along the parent chain, lower-cased (for role mapping).
    fn names(&self, name: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut cur = Some(name.to_string());
        while let Some(c) = cur {
            if out.len() > 16 {
                break;
            }
            let s = self.styles.get(&c);
            let n = s
                .and_then(|s| s.display.clone())
                .unwrap_or_else(|| c.replace("_20_", " "));
            out.push(n.to_ascii_lowercase());
            cur = s.and_then(|s| s.parent.clone());
        }
        out
    }
}

fn text_props(t: &Tag, s: &mut OStyle) {
    if let Some(w) = t.attr("fo:font-weight") {
        s.bold = Some(w == "bold" || w.parse::<u32>().is_ok_and(|n| n >= 600));
    }
    if let Some(v) = t.attr("fo:font-style") {
        s.italic = Some(v == "italic" || v == "oblique");
    }
    if let Some(v) = t.attr("style:text-underline-style") {
        s.underline = Some(v != "none");
    }
    if let Some(v) = t.attr("style:text-line-through-style") {
        s.strike = Some(v != "none");
    }
    if let Some(v) = t.attr("fo:font-variant") {
        s.small_caps = Some(v == "small-caps");
    }
    if let Some(v) = t.attr("style:text-position") {
        let first = v.split_whitespace().next().unwrap_or("0%");
        let (sup, sub) = if first == "super" {
            (true, false)
        } else if first == "sub" {
            (false, true)
        } else {
            let n: f64 = first.trim_end_matches('%').parse().unwrap_or(0.0);
            (n > 0.0, n < 0.0)
        };
        s.sup = Some(sup);
        s.sub = Some(sub);
    }
}

struct ListCtx {
    style: Option<String>,
    counters: [Option<u32>; 11],
}

struct Para {
    runs: Vec<Run>,
    after: Vec<(Block, Option<u32>)>,
}

struct Reader<'p, 'a> {
    out: &'p mut Out,
    pkg: &'p mut Package<'a>,
    st: Styles,
    fmt: Vec<Emphasis>,
    links: Vec<Option<String>>,
    lists: Vec<ListCtx>,
    /// Inside a list item: index of its first block, if already emitted.
    item: Vec<Option<usize>>,
    assets: HashMap<String, (AssetId, u32)>,
    depth: usize,
}

impl<'p, 'a> Reader<'p, 'a> {
    fn enter(&mut self) -> Res<()> {
        self.depth += 1;
        if self.depth > 64 {
            return Err(fail("document structure nested too deeply"));
        }
        Ok(())
    }

    fn block_content(
        &mut self,
        x: &mut Xml,
        end: &str,
        out: &mut Vec<(Block, Option<u32>)>,
    ) -> Res<()> {
        self.enter()?;
        loop {
            match x.next()? {
                Ev::Start(t) => self.block_start(x, t, out)?,
                Ev::End(n) if n == end => break,
                Ev::Eof => return Err(fail("content.xml ends unexpectedly")),
                _ => {}
            }
        }
        self.depth -= 1;
        Ok(())
    }

    fn block_start(&mut self, x: &mut Xml, t: Tag, out: &mut Vec<(Block, Option<u32>)>) -> Res<()> {
        match t.name.as_str() {
            "text:h" | "text:p" => self.paragraph(x, &t, out),
            "text:list" => self.list(x, &t, out),
            "table:table" => self.table(x, out),
            "draw:frame" => {
                let mut p = Para {
                    runs: Vec::new(),
                    after: Vec::new(),
                };
                self.frame(x, &t, &mut p)?;
                out.append(&mut p.after);
                Ok(())
            }
            "office:annotation"
            | "text:tracked-changes"
            | "text:index-title-template"
            | "text:table-of-content-source"
            | "text:alphabetical-index-source"
            | "text:sequence-decls"
            | "text:variable-decls"
            | "office:forms"
            | "text:user-field-decls"
            | "office:event-listeners" => x.skip(),
            _ => Ok(()),
        }
    }

    fn paragraph(&mut self, x: &mut Xml, t: &Tag, out: &mut Vec<(Block, Option<u32>)>) -> Res<()> {
        self.enter()?;
        let style = t.attr("text:style-name").unwrap_or_default().to_string();
        let base = self.st.emphasis(&style, Emphasis::default());
        self.fmt.push(base);
        let mut p = Para {
            runs: Vec::new(),
            after: Vec::new(),
        };
        let end = t.name.clone();
        self.inline(x, &end, &mut p)?;
        self.fmt.pop();
        self.depth -= 1;

        let mut runs = take(&mut p.runs);
        trim_runs(&mut runs);
        if has_content(&runs) {
            let names = self.st.names(&style);
            let src = names.first().cloned();
            let mut value = None;
            let in_item = self.item.last().copied();
            let (role, conf) = if t.name == "text:h" {
                let l = t.int("text:outline-level").unwrap_or(1).clamp(1, 6) as u8;
                (Role::Heading(l), 0.95)
            } else if let Some(None) = in_item {
                let level = self.lists.len().clamp(1, 9) as u8;
                let (ordered, v) = self.list_number(level);
                value = v;
                (Role::ListItem { level, ordered }, 0.95)
            } else if let Some(idx) = in_item.flatten().filter(|&i| i < out.len()) {
                // Further paragraph of the same list item: continue its block.
                if let Some((b, _)) = out.get_mut(idx) {
                    push_run(&mut b.runs, Run::plain(" "));
                    for r in runs {
                        push_run(&mut b.runs, r);
                    }
                }
                out.append(&mut p.after);
                return Ok(());
            } else if names.iter().any(|n| n == "title") {
                (Role::Heading(1), 0.9)
            } else if names.iter().any(|n| n == "subtitle") {
                (Role::Heading(2), 0.9)
            } else if names.iter().any(|n| n.starts_with("heading ")) {
                let l = names
                    .iter()
                    .find_map(|n| n.strip_prefix("heading ")?.trim().parse::<u8>().ok())
                    .unwrap_or(1);
                (Role::Heading(l.clamp(1, 6)), 0.9)
            } else if names.iter().any(|n| n == "caption") {
                (Role::Caption, 0.9)
            } else if names.iter().any(|n| n.contains("quotation")) {
                (Role::BlockQuote, 0.85)
            } else if names.iter().any(|n| n.contains("preformatted")) {
                (Role::Code, 0.85)
            } else {
                (Role::Paragraph, 0.8)
            };
            out.push((
                block(role, runs, prov("odt-style", src.as_deref(), conf)),
                value,
            ));
            if matches!(in_item, Some(None)) {
                if let Some(slot) = self.item.last_mut() {
                    *slot = Some(out.len() - 1);
                }
            }
        }
        out.append(&mut p.after);
        Ok(())
    }

    /// Whether the list level is numbered, and the number this item shows.
    fn list_number(&mut self, level: u8) -> (bool, Option<u32>) {
        let style = self.lists.iter().rev().find_map(|l| l.style.clone());
        let lvl = style
            .as_ref()
            .and_then(|s| self.st.lists.get(s))
            .and_then(|m| m.get(&level))
            .copied()
            .unwrap_or(ListLevel {
                ordered: false,
                start: 1,
            });
        if !lvl.ordered {
            return (false, None);
        }
        let ctx = self.lists.last_mut().expect("in a list");
        let li = (level as usize).min(10);
        let v = ctx.counters[li].map_or(lvl.start, |n| n + 1);
        ctx.counters[li] = Some(v);
        (true, Some(v))
    }

    fn list(&mut self, x: &mut Xml, t: &Tag, out: &mut Vec<(Block, Option<u32>)>) -> Res<()> {
        self.enter()?;
        let style = t
            .attr("text:style-name")
            .map(str::to_string)
            .or_else(|| self.lists.last().and_then(|l| l.style.clone()));
        self.lists.push(ListCtx {
            style,
            counters: [None; 11],
        });
        loop {
            match x.next()? {
                Ev::Start(t) if t.name == "text:list-item" || t.name == "text:list-header" => {
                    if let Some(v) = t.int("text:start-value") {
                        let level = self.lists.len().min(10);
                        if let Some(c) = self.lists.last_mut() {
                            c.counters[level] = Some((v.clamp(1, 1_000_000) as u32) - 1);
                        }
                    }
                    self.item.push(None);
                    let end = t.name.clone();
                    let r = self.list_item(x, &end, out);
                    self.item.pop();
                    r?;
                }
                Ev::Start(_) => x.skip()?,
                Ev::End(n) if n == "text:list" => break,
                Ev::Eof => return Err(fail("content.xml ends inside a list")),
                _ => {}
            }
        }
        self.lists.pop();
        self.depth -= 1;
        Ok(())
    }

    fn list_item(
        &mut self,
        x: &mut Xml,
        end: &str,
        out: &mut Vec<(Block, Option<u32>)>,
    ) -> Res<()> {
        loop {
            match x.next()? {
                Ev::Start(t) if t.name == "text:list" => {
                    // A nested list ends this item's own text.
                    self.list(x, &t, out)?;
                    if let Some(slot) = self.item.last_mut() {
                        *slot = Some(usize::MAX);
                    }
                }
                Ev::Start(t) => self.block_start(x, t, out)?,
                Ev::End(n) if n == end => return Ok(()),
                Ev::Eof => return Err(fail("content.xml ends inside a list item")),
                _ => {}
            }
        }
    }

    fn emphasis(&self) -> Emphasis {
        self.fmt.last().copied().unwrap_or_default()
    }

    fn push_text(&mut self, p: &mut Para, t: &str) {
        let run = Run {
            text: t.to_string(),
            emphasis: self.emphasis(),
            link: self.links.iter().rev().find_map(|l| l.clone()),
            ..Run::default()
        };
        push_run(&mut p.runs, run);
    }

    fn inline(&mut self, x: &mut Xml, end: &str, p: &mut Para) -> Res<()> {
        loop {
            match x.next()? {
                Ev::Text(t) => {
                    // ODF collapses white space; text:s carries intended spaces.
                    let mut s = String::with_capacity(t.len());
                    let mut ws = false;
                    for c in t.chars() {
                        if matches!(c, ' ' | '\n' | '\r' | '\t') {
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
                    self.push_text(p, &s);
                }
                Ev::Start(t) => match t.name.as_str() {
                    "text:span" => {
                        let style = t.attr("text:style-name").unwrap_or_default();
                        let e = self.st.emphasis(style, self.emphasis());
                        self.fmt.push(e);
                        self.inline(x, "text:span", p)?;
                        self.fmt.pop();
                    }
                    "text:a" => {
                        self.links.push(
                            t.attr("xlink:href")
                                .map(str::to_string)
                                .filter(|h| !h.is_empty()),
                        );
                        self.inline(x, "text:a", p)?;
                        self.links.pop();
                    }
                    "text:s" => {
                        let n = t.int("text:c").unwrap_or(1).clamp(1, 1000) as usize;
                        self.push_text(p, &" ".repeat(n));
                    }
                    "text:tab" => self.push_text(p, "\t"),
                    "text:line-break" => self.push_text(p, "\n"),
                    "text:note" => self.note(x, &t, p)?,
                    "draw:frame" => self.frame(x, &t, p)?,
                    "office:annotation" | "text:note-citation" => x.skip()?,
                    _ => {}
                },
                Ev::End(n) if n == end => return Ok(()),
                Ev::End(_) => {}
                Ev::Eof => return Err(fail("content.xml ends inside a paragraph")),
            }
        }
    }

    fn note(&mut self, x: &mut Xml, t: &Tag, p: &mut Para) -> Res<()> {
        let kind = if t.attr("text:note-class") == Some("endnote") {
            NoteKind::Endnote
        } else {
            NoteKind::Footnote
        };
        let mut blocks = Vec::new();
        loop {
            match x.next()? {
                Ev::Start(t) if t.name == "text:note-body" => {
                    let saved_fmt = take(&mut self.fmt);
                    let saved_lists = take(&mut self.lists);
                    let saved_item = take(&mut self.item);
                    let mut items = Vec::new();
                    let r = self.block_content(x, "text:note-body", &mut items);
                    self.fmt = saved_fmt;
                    self.lists = saved_lists;
                    self.item = saved_item;
                    r?;
                    blocks.extend(items.into_iter().map(|(b, _)| b));
                }
                Ev::Start(_) => x.skip()?,
                Ev::End(n) if n == "text:note" => break,
                Ev::Eof => return Err(fail("content.xml ends inside a note")),
                _ => {}
            }
        }
        let id = self.out.doc.add_note(kind, blocks);
        push_run(&mut p.runs, Run::note_ref(id));
        Ok(())
    }

    fn frame(&mut self, x: &mut Xml, t: &Tag, p: &mut Para) -> Res<()> {
        let width_pt = t.attr("svg:width").and_then(length_pt);
        let mut href = None;
        let mut alt = String::new();
        loop {
            match x.next()? {
                Ev::Start(t) => match t.name.as_str() {
                    "draw:image" if href.is_none() => {
                        href = t.attr("xlink:href").map(str::to_string);
                    }
                    "svg:title" | "svg:desc" => {
                        let s = x.text()?;
                        if alt.is_empty() || t.name == "svg:desc" {
                            alt = s.trim().to_string();
                        }
                    }
                    "draw:text-box" => {
                        let saved_item = take(&mut self.item);
                        let saved_lists = take(&mut self.lists);
                        let r = self.block_content(x, "draw:text-box", &mut p.after);
                        self.item = saved_item;
                        self.lists = saved_lists;
                        r?;
                    }
                    _ => {}
                },
                Ev::End(n) if n == "draw:frame" => break,
                Ev::Eof => return Err(fail("content.xml ends inside a frame")),
                _ => {}
            }
        }
        let Some(href) = href.filter(|h| !h.contains("://")) else {
            return Ok(());
        };
        let path = resolve_path("", &href);
        let (asset, w_px) = match self.assets.get(&path) {
            Some(&a) => a,
            None => {
                let Ok(Some(bytes)) = self.pkg.read(&path) else {
                    self.out
                        .warn(format!("image missing from the package: {path}"));
                    return Ok(());
                };
                let (id, w, _h, warn) = add_image(&mut self.out.doc, &path, bytes);
                if let Some(w) = warn {
                    self.out.warn(w);
                }
                self.assets.insert(path, (id, w));
                (id, w)
            }
        };
        let measure = self
            .st
            .text_width_pt
            .unwrap_or_else(|| column_width(&self.out.doc.setup));
        let width = match width_pt {
            Some(w) => ((w / measure).clamp(0.05, 1.0)) as f32,
            None => natural_fraction(w_px, &self.out.doc.setup),
        };
        p.after.push((
            figure_block(asset, alt, width, prov("odt-style", None, 1.0)),
            None,
        ));
        Ok(())
    }

    fn table(&mut self, x: &mut Xml, out: &mut Vec<(Block, Option<u32>)>) -> Res<()> {
        self.enter()?;
        let mut rows: Vec<TableRow> = Vec::new();
        let mut header = false;
        loop {
            match x.next()? {
                Ev::Start(t) => match t.name.as_str() {
                    "table:table-header-rows" => header = true,
                    "table:table-row" => {
                        let r = self.row(x, header)?;
                        rows.push(r);
                    }
                    "table:table-column" | "table:table-columns" | "table:table-column-group" => {}
                    "office:annotation" => x.skip()?,
                    _ => {}
                },
                Ev::End(n) if n == "table:table-header-rows" => header = false,
                Ev::End(n) if n == "table:table" => break,
                Ev::Eof => return Err(fail("content.xml ends inside a table")),
                _ => {}
            }
        }
        self.depth -= 1;
        if !rows.is_empty() {
            let mut b = Block::new(BlockId(0), Role::Table, Vec::new());
            b.prov = prov("odt-style", None, 1.0);
            b.table = Some(Box::new(Table {
                rows,
                col_widths: Vec::new(),
            }));
            out.push((b, None));
        }
        Ok(())
    }

    fn row(&mut self, x: &mut Xml, header: bool) -> Res<TableRow> {
        let mut cells = Vec::new();
        loop {
            match x.next()? {
                Ev::Start(t) if t.name == "table:table-cell" => {
                    let colspan = t
                        .int("table:number-columns-spanned")
                        .unwrap_or(1)
                        .clamp(1, 1000) as u16;
                    let rowspan = t
                        .int("table:number-rows-spanned")
                        .unwrap_or(1)
                        .clamp(1, 1000) as u16;
                    let saved_item = take(&mut self.item);
                    let saved_lists = take(&mut self.lists);
                    let mut items = Vec::new();
                    let r = self.block_content(x, "table:table-cell", &mut items);
                    self.item = saved_item;
                    self.lists = saved_lists;
                    r?;
                    let mut blocks: Vec<Block> = items.into_iter().map(|(b, _)| b).collect();
                    if blocks.is_empty() {
                        blocks.push(Block::new(BlockId(0), Role::Paragraph, Vec::new()));
                    }
                    cells.push(TableCell {
                        blocks,
                        colspan,
                        rowspan,
                    });
                }
                Ev::Start(t) if t.name == "table:covered-table-cell" => {
                    // Normally empty; keep any text it has in the previous cell.
                    let mut items = Vec::new();
                    self.block_content(x, "table:covered-table-cell", &mut items)?;
                    let text: Vec<Block> = items
                        .into_iter()
                        .map(|(b, _)| b)
                        .filter(|b| !b.text().trim().is_empty())
                        .collect();
                    if let Some(c) = cells.last_mut() {
                        c.blocks.extend(text);
                    }
                }
                Ev::End(n) if n == "table:table-row" => break,
                Ev::Eof => return Err(fail("content.xml ends inside a table row")),
                _ => {}
            }
        }
        Ok(TableRow { cells, header })
    }
}

fn furniture(src: &str) -> Res<(Vec<String>, Vec<String>)> {
    let mut x = Xml::new(src);
    let (mut headers, mut footers) = (Vec::new(), Vec::new());
    loop {
        match x.next()? {
            Ev::Start(t)
                if t.name.starts_with("style:header") || t.name.starts_with("style:footer") =>
            {
                if t.name.ends_with("-style") {
                    continue;
                }
                let footer = t.name.starts_with("style:footer");
                let mut lines = Vec::new();
                let mut cur = String::new();
                let mut d = 1;
                loop {
                    match x.next()? {
                        Ev::Start(t) => {
                            d += 1;
                            if t.name == "text:tab" {
                                cur.push('\t');
                            } else if t.name == "text:s" {
                                cur.push(' ');
                            }
                        }
                        Ev::End(n) => {
                            d -= 1;
                            if n == "text:p" || n == "text:h" {
                                if !cur.trim().is_empty() {
                                    lines.push(cur.trim().to_string());
                                }
                                cur.clear();
                            }
                            if d == 0 {
                                break;
                            }
                        }
                        Ev::Text(s) => cur.push_str(&s),
                        Ev::Eof => return Err(fail("styles.xml ends unexpectedly")),
                    }
                }
                let text = lines.join("\n");
                let list = if footer { &mut footers } else { &mut headers };
                if !text.is_empty() && !list.contains(&text) {
                    list.push(text);
                }
            }
            Ev::Eof => break,
            _ => {}
        }
    }
    Ok((headers, footers))
}

fn meta_title(src: &str) -> Option<String> {
    let mut x = Xml::new(src);
    while let Ok(ev) = x.next() {
        match ev {
            Ev::Start(t) if t.name == "dc:title" => {
                return x
                    .text()
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            }
            Ev::Eof => break,
            _ => {}
        }
    }
    None
}

pub(crate) fn import(
    bytes: &[u8],
    file_name: &str,
    setup: PageSetup,
    styles: StyleSheet,
) -> Result<Imported, ImportError> {
    let mut pkg = Package::open(bytes)?;
    let content = pkg
        .read_text("content.xml")?
        .ok_or_else(|| fail("not an OpenDocument text: content.xml is missing"))?;
    let mut out = Out::new(setup, styles, file_name);
    let mut st = Styles::default();
    if let Some(s) = pkg.read_text("styles.xml")? {
        let mut x = Xml::new(&s);
        if let Err(e) = st.read(&mut x, false) {
            out.warn(format!("styles.xml could not be read ({e})"));
        }
        match furniture(&s) {
            Ok((h, f)) => {
                out.doc.furniture.headers = h;
                out.doc.furniture.footers = f;
            }
            Err(e) => out.warn(format!("headers and footers could not be read ({e})")),
        }
    }
    if let Some(m) = pkg.read_text("meta.xml")? {
        if let Some(t) = meta_title(&m) {
            out.doc.meta.title = t;
        }
    }
    // Automatic styles come before the body in content.xml; read them, then the body.
    let mut x = Xml::new(&content);
    st.read(&mut x, true)?;
    let mut items = Vec::new();
    {
        let mut r = Reader {
            out: &mut out,
            pkg: &mut pkg,
            st,
            fmt: Vec::new(),
            links: Vec::new(),
            lists: Vec::new(),
            item: Vec::new(),
            assets: HashMap::new(),
            depth: 0,
        };
        let mut found = false;
        loop {
            match x.next()? {
                Ev::Start(t) if t.name == "office:text" => {
                    found = true;
                    r.block_content(&mut x, "office:text", &mut items)?;
                }
                Ev::Eof => break,
                _ => {}
            }
        }
        if !found {
            return Err(fail("not an OpenDocument text: no office:text body"));
        }
    }
    let (mut blocks, values): (Vec<Block>, Vec<Option<u32>>) = items.into_iter().unzip();
    fix_list_starts(&mut blocks, &values);
    for b in blocks {
        out.push(b);
    }
    Ok(out.finish(SourceKind::Odt, file_name))
}
