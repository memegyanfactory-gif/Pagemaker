//! Markdown reader (IMP-11) on `pulldown-cmark`: headings, paragraphs, emphasis,
//! code, links, nested lists, quotes, code blocks, tables, images, footnotes and
//! YAML front matter.

use std::collections::HashMap;
use std::mem::take;
use std::path::Path;

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use pm_model::doc::{
    Block, BlockId, Emphasis, NoteId, NoteKind, Role, Run, StyleSheet, Table, TableCell, TableRow,
};
use pm_model::import::{ImportError, Imported, SourceKind};
use pm_model::page::PageSetup;

use crate::common::{
    add_image, block, figure_block, fix_list_starts, has_content, natural_fraction, prov, push_run,
    runs_text, trim_runs, Out,
};

/// Content signals that a text file is Markdown (used when the extension is unknown).
pub(crate) fn looks_like_markdown(s: &str) -> bool {
    let mut score = 0;
    for line in s.lines().take(400) {
        let t = line.trim_start();
        let hashes = t.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&hashes) && t[hashes..].starts_with(' ') {
            score += 2;
        }
        if t.starts_with("```") || t.starts_with("~~~") {
            score += 2;
        }
        if t.starts_with('|') && t.contains("---") {
            score += 2;
        }
        if t.contains("](") && t.contains('[') {
            score += 1;
        }
        if t.contains("**") || t.starts_with("> ") {
            score += 1;
        }
    }
    score >= 2
}

struct ListCtx {
    ordered: bool,
    next: u64,
    in_item: bool,
    /// Block index (in the current target) of the current item's first paragraph.
    item_block: Option<usize>,
}

struct Target {
    blocks: Vec<Block>,
    values: Vec<Option<u32>>,
    note: Option<NoteId>,
}

struct TableB {
    rows: Vec<TableRow>,
    cells: Vec<TableCell>,
}

struct Md<'b> {
    out: Out,
    base_dir: Option<&'b Path>,
    targets: Vec<Target>,
    runs: Vec<Run>,
    italic: u32,
    bold: u32,
    strike: u32,
    links: Vec<String>,
    quote: u32,
    lists: Vec<ListCtx>,
    heading: Option<u8>,
    code: Option<(String, Option<String>)>,
    table: Option<TableB>,
    image: Option<(String, String, String)>,
    metadata: Option<String>,
    notes: HashMap<String, NoteId>,
}

fn level(l: HeadingLevel) -> u8 {
    l as u8
}

/// Remove tags from an HTML fragment, keeping the text.
pub(crate) fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    let mut in_comment = false;
    let b = s.as_bytes();
    let mut i = 0;
    while i < s.len() {
        if in_comment {
            if s[i..].starts_with("-->") {
                in_comment = false;
                i += 3;
            } else {
                i += 1;
            }
            continue;
        }
        if !in_tag && s[i..].starts_with("<!--") {
            in_comment = true;
            i += 4;
            continue;
        }
        let c = b[i];
        if c == b'<'
            && b.get(i + 1)
                .is_some_and(|n| n.is_ascii_alphabetic() || *n == b'/' || *n == b'!')
        {
            in_tag = true;
            i += 1;
            continue;
        }
        if in_tag {
            if c == b'>' {
                in_tag = false;
            }
            i += 1;
            continue;
        }
        let ch = s[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    crate::html::decode_entities(&out)
}

impl<'b> Md<'b> {
    fn target(&mut self) -> &mut Target {
        self.targets.last_mut().expect("root target")
    }

    fn emphasis(&self) -> Emphasis {
        Emphasis {
            italic: self.italic > 0,
            bold: self.bold > 0,
            strike: self.strike > 0,
            ..Emphasis::default()
        }
    }

    fn text(&mut self, t: &str) {
        let run = Run {
            text: t.to_string(),
            emphasis: self.emphasis(),
            link: self.links.last().cloned(),
            ..Run::default()
        };
        push_run(&mut self.runs, run);
    }

    fn note_id(&mut self, label: &str) -> NoteId {
        if let Some(&n) = self.notes.get(label) {
            return n;
        }
        let n = self.out.doc.add_note(NoteKind::Footnote, Vec::new());
        self.notes.insert(label.to_string(), n);
        n
    }

    fn push_block(&mut self, b: Block, value: Option<u32>) -> usize {
        let t = self.target();
        t.blocks.push(b);
        t.values.push(value);
        t.blocks.len() - 1
    }

    /// End of a paragraph-like span: make a block from the collected runs.
    fn flush(&mut self) {
        let mut runs = take(&mut self.runs);
        trim_runs(&mut runs);
        if !has_content(&runs) {
            return;
        }
        if let Some(l) = self.heading {
            self.push_block(
                block(Role::Heading(l), runs, prov("markdown", None, 1.0)),
                None,
            );
            return;
        }
        let depth = self.lists.len();
        if let Some(list) = self.lists.last_mut().filter(|l| l.in_item) {
            if let Some(idx) = list.item_block {
                // A further paragraph of the same item continues its block.
                let t = self.targets.last_mut().expect("root target");
                if let Some(b) = t.blocks.get_mut(idx) {
                    push_run(&mut b.runs, Run::plain(" "));
                    for r in runs {
                        push_run(&mut b.runs, r);
                    }
                    return;
                }
            }
            let ordered = list.ordered;
            let value = ordered.then_some(list.next.min(u32::MAX as u64) as u32);
            list.next += 1;
            let role = Role::ListItem {
                level: depth.clamp(1, 9) as u8,
                ordered,
            };
            let idx = self.push_block(block(role, runs, prov("markdown", None, 1.0)), value);
            if let Some(list) = self.lists.last_mut() {
                list.item_block = Some(idx);
            }
            return;
        }
        let role = if self.quote > 0 {
            Role::BlockQuote
        } else {
            Role::Paragraph
        };
        self.push_block(block(role, runs, prov("markdown", None, 1.0)), None);
    }

    fn image(&mut self, dest: String, title: String, alt: String) {
        let is_url = dest.contains("://") || dest.starts_with("data:");
        let bytes = if is_url {
            None
        } else {
            let rel = dest.replace("%20", " ");
            self.base_dir.and_then(|d| std::fs::read(d.join(&rel)).ok())
        };
        match bytes.filter(|b| imagesize::blob_size(b).is_ok()) {
            Some(b) if self.table.is_none() => {
                self.flush();
                let (asset, w, _h, warn) = add_image(&mut self.out.doc, &dest, b);
                if let Some(w) = warn {
                    self.out.warn(w);
                }
                let width = natural_fraction(w, &self.out.doc.setup);
                let alt = if alt.trim().is_empty() { title } else { alt };
                let fig = figure_block(asset, alt, width, prov("markdown", None, 1.0));
                self.push_block(fig, None);
            }
            _ => {
                self.out.warn(format!("image not found: {dest}"));
                if !alt.is_empty() {
                    self.text(&alt);
                }
            }
        }
    }

    fn metadata(&mut self, src: &str) {
        for line in src.lines() {
            let Some((k, v)) = line.split_once(':') else {
                continue;
            };
            let v = v.trim().trim_matches(['"', '\'']).trim().to_string();
            match k.trim().to_ascii_lowercase().as_str() {
                "title" if !v.is_empty() => self.out.doc.meta.title = v,
                "author" if !v.is_empty() => self.out.doc.meta.author = v,
                "lang" | "language" if !v.is_empty() => self.out.doc.meta.language = v,
                _ => {}
            }
        }
    }

    fn event(&mut self, ev: Event) {
        match ev {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(t) => {
                if let Some(m) = &mut self.metadata {
                    m.push_str(&t);
                } else if let Some((c, _)) = &mut self.code {
                    c.push_str(&t);
                } else if let Some((_, _, alt)) = &mut self.image {
                    alt.push_str(&t);
                } else {
                    self.text(&t);
                }
            }
            Event::Code(t) => {
                if let Some((_, _, alt)) = &mut self.image {
                    alt.push_str(&t);
                } else {
                    let mut e = self.emphasis();
                    e.code = true;
                    let run = Run {
                        text: t.to_string(),
                        emphasis: e,
                        link: self.links.last().cloned(),
                        ..Run::default()
                    };
                    push_run(&mut self.runs, run);
                }
            }
            Event::Html(t) | Event::InlineHtml(t) => {
                let s = strip_tags(&t);
                if !s.trim().is_empty() {
                    self.text(&s.replace('\n', " "));
                }
            }
            Event::FootnoteReference(label) => {
                let n = self.note_id(&label);
                push_run(&mut self.runs, Run::note_ref(n));
            }
            Event::SoftBreak => {
                if let Some((_, _, alt)) = &mut self.image {
                    alt.push(' ');
                } else {
                    self.text(" ");
                }
            }
            Event::HardBreak => self.text("\n"),
            Event::Rule => self.flush(),
            Event::TaskListMarker(done) => self.text(if done { "[x] " } else { "[ ] " }),
            Event::InlineMath(t) | Event::DisplayMath(t) => self.text(&t),
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => {}
            Tag::Heading { level: l, .. } => {
                self.flush();
                self.heading = Some(level(l));
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.quote += 1;
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                let info = match kind {
                    CodeBlockKind::Fenced(i) if !i.is_empty() => Some(i.to_string()),
                    _ => None,
                };
                self.code = Some((String::new(), info));
            }
            Tag::HtmlBlock => self.flush(),
            Tag::List(start) => {
                self.flush();
                self.lists.push(ListCtx {
                    ordered: start.is_some(),
                    next: start.unwrap_or(1),
                    in_item: false,
                    item_block: None,
                });
            }
            Tag::Item => {
                self.flush();
                if let Some(l) = self.lists.last_mut() {
                    l.in_item = true;
                    l.item_block = None;
                }
            }
            Tag::FootnoteDefinition(label) => {
                self.flush();
                let n = self.note_id(&label);
                self.targets.push(Target {
                    blocks: Vec::new(),
                    values: Vec::new(),
                    note: Some(n),
                });
            }
            Tag::Table(_) => {
                self.flush();
                self.table = Some(TableB {
                    rows: Vec::new(),
                    cells: Vec::new(),
                });
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(t) = &mut self.table {
                    t.cells.clear();
                }
            }
            Tag::TableCell => self.runs.clear(),
            Tag::Emphasis => self.italic += 1,
            Tag::Strong => self.bold += 1,
            Tag::Strikethrough => self.strike += 1,
            Tag::Link { dest_url, .. } => self.links.push(dest_url.to_string()),
            Tag::Image {
                dest_url, title, ..
            } => self.image = Some((dest_url.to_string(), title.to_string(), String::new())),
            Tag::MetadataBlock(_) => self.metadata = Some(String::new()),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => self.flush(),
            TagEnd::Heading(_) => {
                self.flush();
                self.heading = None;
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
            }
            TagEnd::CodeBlock => {
                if let Some((mut c, info)) = self.code.take() {
                    while c.ends_with('\n') {
                        c.pop();
                    }
                    if !c.trim().is_empty() {
                        let mut b =
                            block(Role::Code, vec![Run::plain(c)], prov("markdown", None, 1.0));
                        b.prov.as_mut().expect("prov").source_style = info;
                        self.push_block(b, None);
                    }
                }
            }
            TagEnd::HtmlBlock => self.flush(),
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::Item => {
                self.flush();
                if let Some(l) = self.lists.last_mut() {
                    l.in_item = false;
                    l.item_block = None;
                }
            }
            TagEnd::FootnoteDefinition => {
                self.flush();
                if self.targets.len() > 1 {
                    let t = self.targets.pop().expect("note target");
                    if let Some(n) = t.note {
                        if let Some(note) = self.out.doc.notes.iter_mut().find(|x| x.id == n) {
                            note.blocks.extend(t.blocks);
                        }
                    }
                }
            }
            TagEnd::TableCell => {
                let mut runs = take(&mut self.runs);
                trim_runs(&mut runs);
                if let Some(t) = &mut self.table {
                    t.cells.push(TableCell::runs(runs));
                }
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                if let Some(t) = &mut self.table {
                    let cells = take(&mut t.cells);
                    t.rows.push(TableRow {
                        cells,
                        header: matches!(tag, TagEnd::TableHead),
                    });
                }
            }
            TagEnd::Table => {
                if let Some(t) = self.table.take() {
                    let mut b = Block::new(BlockId(0), Role::Table, Vec::new());
                    b.prov = prov("markdown", None, 1.0);
                    b.table = Some(Box::new(Table {
                        rows: t.rows,
                        col_widths: Vec::new(),
                    }));
                    self.push_block(b, None);
                }
            }
            TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
            TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
            TagEnd::Strikethrough => self.strike = self.strike.saturating_sub(1),
            TagEnd::Link => {
                self.links.pop();
            }
            TagEnd::Image => {
                if let Some((dest, title, alt)) = self.image.take() {
                    self.image(dest, title, alt);
                }
            }
            TagEnd::MetadataBlock(_) => {
                if let Some(m) = self.metadata.take() {
                    self.metadata(&m);
                }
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
    let (raw, enc) = crate::text::decode(bytes);
    let src = raw.replace("\r\n", "\n");
    let mut out = Out::new(setup, styles, file_name);
    if enc != "UTF-8" {
        out.warn(format!("text decoded as {enc}"));
    }
    let opts = Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    let mut md = Md {
        out,
        base_dir,
        targets: vec![Target {
            blocks: Vec::new(),
            values: Vec::new(),
            note: None,
        }],
        runs: Vec::new(),
        italic: 0,
        bold: 0,
        strike: 0,
        links: Vec::new(),
        quote: 0,
        lists: Vec::new(),
        heading: None,
        code: None,
        table: None,
        image: None,
        metadata: None,
        notes: HashMap::new(),
    };
    for ev in Parser::new_ext(&src, opts) {
        md.event(ev);
    }
    md.flush();
    // Unclosed footnote definitions (should not happen) fold into the root.
    while md.targets.len() > 1 {
        let t = md.targets.pop().expect("target");
        md.targets[0].blocks.extend(t.blocks);
        md.targets[0].values.extend(t.values);
    }
    let Md {
        mut out,
        mut targets,
        ..
    } = md;
    let root = targets.pop().expect("root target");
    let mut blocks = root.blocks;
    fix_list_starts(&mut blocks, &root.values);
    for b in blocks {
        out.push(b);
    }
    let empty: Vec<usize> = out
        .doc
        .notes
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            n.blocks
                .iter()
                .all(|b| runs_text(&b.runs).trim().is_empty())
        })
        .map(|(i, _)| i)
        .collect();
    if !empty.is_empty() {
        out.warn(format!(
            "{} footnote reference(s) have no definition",
            empty.len()
        ));
    }
    Ok(out.finish(SourceKind::Markdown, file_name))
}
