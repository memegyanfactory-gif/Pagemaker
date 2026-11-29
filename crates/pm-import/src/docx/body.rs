//! One-pass reader for WordprocessingML story parts (`document.xml`, notes,
//! headers and footers): paragraphs, runs, fields, tables, drawings.

use std::collections::HashMap;
use std::mem::take;

use pm_model::doc::{
    AssetId, Block, BlockId, Emphasis, NoteId, NoteKind, Provenance, Role, Run, Table, TableCell,
    TableRow,
};

use super::styles::{
    apply_ppr, heading_level_from_name, is_change_record, on, read_rpr, Numbering, ParaProps,
    RunProps, Styles, Vert,
};
use crate::common::{
    add_image, block, fail, figure_block, has_content, natural_fraction, prov, push_run,
    resolve_path, trim_runs, Out, Package, Res,
};
use crate::xml::{Ev, Tag, Xml};

/// One relationship of a part.
#[derive(Debug, Clone)]
pub(crate) struct Rel {
    pub typ: String,
    pub target: String,
    pub external: bool,
}

pub(crate) type Rels = HashMap<String, Rel>;

/// Side information about a block that the rules pass (IMP-10) needs but the
/// document model does not keep.
#[derive(Debug, Clone, Default)]
pub(crate) struct Hints {
    /// Non-whitespace characters, and how many of them are bold / monospaced.
    pub chars: u32,
    pub bold: u32,
    pub mono: u32,
    /// Sum of (size in half-points × chars) over characters with a known size.
    pub size_weighted: u64,
    pub sized: u32,
    /// The role came from a style or structure, not from the default paragraph style.
    pub explicit: bool,
    /// Number shown by an ordered list item.
    pub list_value: Option<u32>,
    /// Left indent in twips.
    pub ind_left: i64,
}

impl Hints {
    pub fn avg_size(&self) -> Option<f64> {
        (self.sized > 0).then(|| self.size_weighted as f64 / self.sized as f64)
    }
}

pub(crate) struct Item {
    pub block: Block,
    pub hints: Hints,
}

fn is_mono(font: &str) -> bool {
    let f = font.to_ascii_lowercase();
    [
        "courier",
        "consolas",
        "mono",
        "menlo",
        "monaco",
        "lucida console",
        "source code",
        "fira code",
        "inconsolata",
        "andale",
        "lucida sans typewriter",
    ]
    .iter()
    .any(|m| f.contains(m))
}

/// State shared by all parts of one package.
pub(crate) struct Ctx<'a> {
    pub out: Out,
    pub pkg: Package<'a>,
    pub styles: Styles,
    pub numbering: Numbering,
    /// Image path in the package → asset and pixel width.
    pub assets: HashMap<String, (AssetId, u32)>,
    /// Parsed note bodies keyed by (is endnote, id), waiting for their reference.
    pub pending_notes: HashMap<(bool, String), Vec<Block>>,
    pub note_ids: HashMap<(bool, String), NoteId>,
    /// Source text width in twips, from the body's `w:sectPr`.
    pub text_width_twips: Option<f64>,
}

#[derive(Default)]
struct Field {
    instr: String,
    pushed_link: bool,
}

/// Paragraph being read.
#[derive(Default)]
struct Para {
    direct: ParaProps,
    resolved: bool,
    style_id: String,
    style_name: String,
    props: ParaProps,
    base_rpr: RunProps,
    runs: Vec<Run>,
    hints: Hints,
    before: Vec<Item>,
    after: Vec<Item>,
    role: Option<(Role, Option<Provenance>, Hints)>,
    started: bool,
}

impl Para {
    fn resolve(&mut self, styles: &Styles) {
        if self.resolved {
            return;
        }
        self.resolved = true;
        self.base_rpr = styles.doc_rpr.clone();
        if let Some((id, r)) = styles.para(self.direct.style.as_deref()) {
            self.style_id = id.to_string();
            self.style_name = r.name.clone();
            self.props = r.ppr.clone();
            self.base_rpr.over(&r.rpr);
        } else if let Some(s) = &self.direct.style {
            self.style_id = s.clone();
            self.style_name = s.clone();
        }
        let direct = self.direct.clone();
        self.props.over(&direct);
    }
}

/// Parse a symbol character code such as "F0B7".
fn sym_char(hex: &str) -> Option<char> {
    u32::from_str_radix(hex.trim(), 16)
        .ok()
        .and_then(char::from_u32)
}

/// URL of a `HYPERLINK` field instruction.
pub(crate) fn field_link(instr: &str) -> Option<String> {
    let t = instr.trim();
    if !t
        .get(..9)
        .is_some_and(|p| p.eq_ignore_ascii_case("HYPERLINK"))
    {
        return None;
    }
    let rest = &t[9..];
    let quoted = |s: &str| -> Option<String> {
        let a = s.find('"')?;
        let b = s[a + 1..].find('"')?;
        Some(s[a + 1..a + 1 + b].to_string())
    };
    if let Some(i) = rest.find("\\l") {
        let url = quoted(&rest[..i]).unwrap_or_default();
        let anchor = quoted(&rest[i..]).unwrap_or_default();
        return Some(format!("{url}#{anchor}"));
    }
    quoted(rest)
        .or_else(|| rest.split_whitespace().next().map(str::to_string))
        .filter(|s| !s.is_empty())
}

/// Parse a VML length such as "415.5pt" or "2in" into points.
fn vml_length_pt(style: &str, key: &str) -> Option<f64> {
    for decl in style.split(';') {
        let Some((k, v)) = decl.split_once(':') else {
            continue;
        };
        if k.trim().eq_ignore_ascii_case(key) {
            let v = v.trim();
            let num_end = v
                .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
                .unwrap_or(v.len());
            let n: f64 = v[..num_end].parse().ok()?;
            return Some(match &v[num_end..] {
                "in" => n * 72.0,
                "cm" => n * 72.0 / 2.54,
                "mm" => n * 72.0 / 25.4,
                "px" => n * 0.75,
                _ => n,
            });
        }
    }
    None
}

/// Reader for one part.
pub(crate) struct Part<'c, 'a> {
    cx: &'c mut Ctx<'a>,
    rels: &'c Rels,
    dir: String,
    /// Header/footer: images are not extracted.
    furniture: bool,
    /// Page breaks become blocks (top-level body only).
    breaks: bool,
    links: Vec<Option<String>>,
    fields: Vec<Field>,
    depth: usize,
    warned_textbox: bool,
}

impl<'c, 'a> Part<'c, 'a> {
    pub fn new(cx: &'c mut Ctx<'a>, rels: &'c Rels, dir: &str, body: bool) -> Part<'c, 'a> {
        Part {
            cx,
            rels,
            dir: dir.to_string(),
            furniture: false,
            breaks: body,
            links: Vec::new(),
            fields: Vec::new(),
            depth: 0,
            warned_textbox: false,
        }
    }

    pub fn furniture(mut self) -> Self {
        self.furniture = true;
        self.breaks = false;
        self
    }

    fn enter(&mut self) -> Res<()> {
        self.depth += 1;
        if self.depth > 64 {
            return Err(fail("document structure nested too deeply"));
        }
        Ok(())
    }

    // ------------------------------------------------------------ containers

    /// `document.xml`: everything inside `w:body`.
    pub fn document(&mut self, x: &mut Xml, out: &mut Vec<Item>) -> Res<()> {
        let mut found = false;
        loop {
            match x.next()? {
                Ev::Start(t) if t.name == "w:body" => {
                    found = true;
                    self.block_content(x, "w:body", out)?;
                }
                Ev::Start(t) if t.name == "w:background" => x.skip()?,
                Ev::Eof => break,
                _ => {}
            }
        }
        if !found {
            return Err(fail("not a Word document: no w:body in the main part"));
        }
        Ok(())
    }

    /// `footnotes.xml` / `endnotes.xml`: note bodies, kept until referenced (IMP-06).
    pub fn notes(&mut self, x: &mut Xml, endnote: bool) -> Res<()> {
        self.breaks = false;
        loop {
            match x.next()? {
                Ev::Start(t) if t.name == "w:footnote" || t.name == "w:endnote" => {
                    if matches!(
                        t.attr("w:type"),
                        Some("separator" | "continuationSeparator" | "continuationNotice")
                    ) {
                        x.skip()?;
                        continue;
                    }
                    let id = t.attr("w:id").unwrap_or_default().to_string();
                    let mut items = Vec::new();
                    self.block_content(x, &t.name, &mut items)?;
                    let blocks = items.into_iter().map(|i| i.block).collect();
                    self.cx.pending_notes.insert((endnote, id), blocks);
                }
                Ev::Eof => return Ok(()),
                _ => {}
            }
        }
    }

    /// Header or footer part: its text (IMP-09).
    pub fn furniture_text(&mut self, x: &mut Xml) -> Res<String> {
        let mut items = Vec::new();
        loop {
            match x.next()? {
                Ev::Start(t) if t.name == "w:hdr" || t.name == "w:ftr" => {
                    self.block_content(x, &t.name, &mut items)?
                }
                Ev::Eof => break,
                _ => {}
            }
        }
        Ok(items
            .iter()
            .map(|i| i.block.text().trim().to_string())
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join("\n"))
    }

    fn block_content(&mut self, x: &mut Xml, end: &str, out: &mut Vec<Item>) -> Res<()> {
        self.enter()?;
        loop {
            match x.next()? {
                Ev::Start(t) => self.block_start(x, t, out)?,
                Ev::End(n) if n == end => break,
                Ev::End(_) | Ev::Text(_) => {}
                Ev::Eof => return Err(fail("document part ends unexpectedly")),
            }
        }
        self.depth -= 1;
        Ok(())
    }

    /// A start tag at block level. Unknown wrappers (`w:sdt`, `w:customXml`,
    /// `w:ins`, `mc:AlternateContent`…) are transparent.
    fn block_start(&mut self, x: &mut Xml, t: Tag, out: &mut Vec<Item>) -> Res<()> {
        match t.name.as_str() {
            "w:p" => self.paragraph(x, out),
            "w:tbl" => self.table(x, out),
            "w:sectPr" => self.sect_pr(x),
            "w:del" | "w:moveFrom" | "w:sdtPr" | "w:sdtEndPr" | "w:tblPr" => x.skip(),
            n if is_change_record(n) => x.skip(),
            _ => Ok(()),
        }
    }

    fn sect_pr(&mut self, x: &mut Xml) -> Res<()> {
        let (mut w, mut l, mut r) = (None, 0.0, 0.0);
        loop {
            match x.next()? {
                Ev::Start(t) if is_change_record(&t.name) => x.skip()?,
                Ev::Start(t) if t.name == "w:pgSz" => w = t.int("w:w").map(|v| v as f64),
                Ev::Start(t) if t.name == "w:pgMar" => {
                    l = t.int("w:left").unwrap_or(1440) as f64;
                    r = t.int("w:right").unwrap_or(1440) as f64;
                }
                Ev::End(n) if n == "w:sectPr" => break,
                Ev::Eof => return Err(fail("document part ends unexpectedly")),
                _ => {}
            }
        }
        if let Some(w) = w {
            let tw = w - l - r;
            if tw > 100.0 {
                self.cx.text_width_twips = Some(tw);
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------ paragraphs

    fn paragraph(&mut self, x: &mut Xml, out: &mut Vec<Item>) -> Res<()> {
        self.enter()?;
        let mut p = Para::default();
        loop {
            match x.next()? {
                Ev::Start(t) => match t.name.as_str() {
                    "w:pPr" => self.ppr(x, &mut p)?,
                    "w:r" => self.run(x, &mut p, out)?,
                    "w:hyperlink" => {
                        let l = self.hyperlink_target(&t);
                        self.links.push(l);
                    }
                    "w:fldSimple" => {
                        let l = t.attr("w:instr").and_then(field_link);
                        self.links.push(l);
                    }
                    "m:oMathPara" | "m:oMath" => {
                        let s = x.text()?;
                        if !s.is_empty() {
                            push_run(&mut p.runs, Run::plain(s));
                            self.cx
                                .out
                                .warn("equations were imported as plain text (IMP-37)");
                        }
                    }
                    "w:del" | "w:moveFrom" | "w:sdtPr" | "w:sdtEndPr" => x.skip()?,
                    n if is_change_record(n) => x.skip()?,
                    "w:p" => self.paragraph(x, &mut p.after)?,
                    "w:tbl" => self.table(x, &mut p.after)?,
                    _ => {}
                },
                Ev::End(n) => match n.as_str() {
                    "w:p" => break,
                    "w:hyperlink" | "w:fldSimple" => {
                        self.links.pop();
                    }
                    _ => {}
                },
                Ev::Text(_) => {}
                Ev::Eof => return Err(fail("document part ends inside a paragraph")),
            }
        }
        self.finish_para(&mut p, out);
        self.depth -= 1;
        Ok(())
    }

    fn ppr(&mut self, x: &mut Xml, p: &mut Para) -> Res<()> {
        loop {
            match x.next()? {
                Ev::Start(t) => match t.name.as_str() {
                    n if is_change_record(n) => x.skip()?,
                    "w:rPr" => x.skip()?,
                    "w:sectPr" => self.sect_pr(x)?,
                    _ => apply_ppr(&t, &mut p.direct),
                },
                Ev::End(n) if n == "w:pPr" => break,
                Ev::Eof => return Err(fail("document part ends inside w:pPr")),
                _ => {}
            }
        }
        p.resolve(&self.cx.styles);
        Ok(())
    }

    fn hyperlink_target(&self, t: &Tag) -> Option<String> {
        if let Some(rel) = t.attr("r:id").and_then(|id| self.rels.get(id)) {
            let anchor = t
                .attr("w:anchor")
                .map(|a| format!("#{a}"))
                .unwrap_or_default();
            return Some(format!("{}{anchor}", rel.target));
        }
        t.attr("w:anchor").map(|a| format!("#{a}"))
    }

    /// Role of the paragraph from its style and numbering (IMP-04, IMP-05). Computed
    /// once per paragraph, so list counters advance once.
    fn para_role(&mut self, p: &mut Para) -> (Role, Option<Provenance>, Hints) {
        if let Some(r) = &p.role {
            return r.clone();
        }
        p.resolve(&self.cx.styles);
        let name = p.style_name.clone();
        let src = (!name.is_empty()).then_some(name.as_str());
        let mut hints = Hints {
            explicit: true,
            ind_left: p.props.ind_left.unwrap_or(0),
            ..Hints::default()
        };
        let heading = p
            .direct
            .outline
            .filter(|&o| o < 9)
            .map(|o| o + 1)
            .or_else(|| heading_level_from_name(&name, &p.style_id))
            .or_else(|| p.props.outline.filter(|&o| o < 9).map(|o| o + 1));
        let mut result = None;
        if let Some(l) = heading {
            result = Some((Role::Heading(l.min(6)), prov("docx-style", src, 0.95)));
        } else if let Some(num) = p.props.num_id.filter(|&n| n != 0) {
            let ilvl = p.props.ilvl.unwrap_or(0);
            let cx = &mut *self.cx;
            if let Some(li) = cx.numbering.next(num, ilvl, &cx.styles) {
                if !li.no_marker {
                    if li.ordered {
                        hints.list_value = Some(li.value);
                    }
                    let role = Role::ListItem {
                        level: li.level,
                        ordered: li.ordered,
                    };
                    result = Some((role, prov("docx-style", src, 0.95)));
                }
            }
        }
        let result = result.unwrap_or_else(|| {
            let l = name.to_ascii_lowercase();
            if l.contains("caption") {
                (Role::Caption, prov("docx-style", src, 0.9))
            } else if l.contains("quote") || l == "block text" {
                (Role::BlockQuote, prov("docx-style", src, 0.85))
            } else if l.contains("code")
                || l.contains("preformatted")
                || l == "plain text"
                || l == "macro text"
            {
                (Role::Code, prov("docx-style", src, 0.85))
            } else {
                hints.explicit = false;
                (Role::Paragraph, prov("docx-style", src, 0.8))
            }
        });
        let r = (result.0, result.1, hints);
        p.role = Some(r.clone());
        r
    }

    /// Emit what has been collected so far as a block (paragraph end or page break).
    fn emit_segment(&mut self, p: &mut Para, out: &mut Vec<Item>) {
        let (role, pv, mut hints) = self.para_role(p);
        if !p.started {
            p.started = true;
            if self.breaks && p.props.page_break_before == Some(true) {
                out.push(page_break_item());
            }
        }
        out.append(&mut p.before);
        let mut runs = take(&mut p.runs);
        trim_runs(&mut runs);
        let h = take(&mut p.hints);
        if has_content(&runs) {
            hints.chars = h.chars;
            hints.bold = h.bold;
            hints.mono = h.mono;
            hints.size_weighted = h.size_weighted;
            hints.sized = h.sized;
            out.push(Item {
                block: block(role, runs, pv),
                hints,
            });
        }
    }

    fn finish_para(&mut self, p: &mut Para, out: &mut Vec<Item>) {
        self.emit_segment(p, out);
        out.append(&mut p.after);
    }

    // ------------------------------------------------------------ runs

    fn run(&mut self, x: &mut Xml, p: &mut Para, out: &mut Vec<Item>) -> Res<()> {
        p.resolve(&self.cx.styles);
        let mut rp = RunProps::default();
        let mut buf = String::new();
        loop {
            match x.next()? {
                Ev::Start(t) => match t.name.as_str() {
                    "w:rPr" => read_rpr(x, &mut rp)?,
                    "w:t" => buf.push_str(&x.text()?),
                    "w:tab" | "w:ptab" => buf.push('\t'),
                    "w:br" => {
                        if t.attr("w:type") == Some("page") {
                            self.flush(p, &rp, &mut buf);
                            if self.breaks {
                                self.emit_segment(p, out);
                                out.append(&mut p.after);
                                out.push(page_break_item());
                            }
                        } else {
                            buf.push('\n');
                        }
                    }
                    "w:cr" => buf.push('\n'),
                    "w:noBreakHyphen" => buf.push('\u{2011}'),
                    "w:softHyphen" => buf.push('\u{ad}'),
                    "w:sym" => {
                        if let Some(c) = t.attr("w:char").and_then(sym_char) {
                            buf.push(c);
                        }
                    }
                    "w:footnoteReference" | "w:endnoteReference" => {
                        self.flush(p, &rp, &mut buf);
                        let endnote = t.name == "w:endnoteReference";
                        if let Some(id) = t.attr("w:id") {
                            let nid = self.note_ref(endnote, id);
                            push_run(&mut p.runs, Run::note_ref(nid));
                        }
                    }
                    "w:fldChar" => {
                        self.flush(p, &rp, &mut buf);
                        self.fld_char(&t);
                    }
                    "w:instrText" => {
                        let s = x.text()?;
                        if let Some(f) = self.fields.last_mut() {
                            f.instr.push_str(&s);
                        }
                    }
                    "w:delText" | "w:delInstrText" | "mc:Fallback" => x.skip()?,
                    "w:drawing" => {
                        self.flush(p, &rp, &mut buf);
                        self.drawing(x, p)?;
                    }
                    "w:pict" | "w:object" => {
                        self.flush(p, &rp, &mut buf);
                        let end = t.name.clone();
                        self.vml(x, p, &end)?;
                    }
                    n if is_change_record(n) => x.skip()?,
                    _ => {}
                },
                Ev::End(n) if n == "w:r" => break,
                Ev::End(_) | Ev::Text(_) => {}
                Ev::Eof => return Err(fail("document part ends inside a run")),
            }
        }
        self.flush(p, &rp, &mut buf);
        Ok(())
    }

    /// Turn buffered text into a run with resolved formatting (IMP-03).
    fn flush(&mut self, p: &mut Para, direct: &RunProps, buf: &mut String) {
        if buf.is_empty() {
            return;
        }
        let styles = &self.cx.styles;
        let mut eff = p.base_rpr.clone();
        if let Some(cs) = direct.style.as_deref().and_then(|s| styles.get(s)) {
            eff.over(&cs.rpr);
        }
        eff.over(direct);
        let link = self.links.iter().rev().find_map(|l| l.clone());
        let underline = if link.is_some() {
            direct.underline
        } else {
            eff.underline
        };
        let emphasis = Emphasis {
            bold: eff.bold.unwrap_or(false),
            italic: eff.italic.unwrap_or(false),
            underline: underline.unwrap_or(false),
            strike: eff.strike.unwrap_or(false),
            superscript: eff.vert == Some(Vert::Super),
            subscript: eff.vert == Some(Vert::Sub),
            small_caps: eff.small_caps.unwrap_or(false),
            code: false,
        };
        let n = buf.chars().filter(|c| !c.is_whitespace()).count() as u32;
        let h = &mut p.hints;
        h.chars += n;
        if emphasis.bold {
            h.bold += n;
        }
        if eff.font.as_deref().is_some_and(is_mono) {
            h.mono += n;
        }
        if let Some(sz) = eff.size {
            h.size_weighted += sz as u64 * n as u64;
            h.sized += n;
        }
        push_run(
            &mut p.runs,
            Run {
                text: take(buf),
                emphasis,
                link,
                ..Run::default()
            },
        );
    }

    fn fld_char(&mut self, t: &Tag) {
        match t.attr("w:fldCharType") {
            Some("begin") => self.fields.push(Field::default()),
            Some("separate") => {
                if let Some(f) = self.fields.last_mut() {
                    if let Some(l) = field_link(&f.instr) {
                        f.pushed_link = true;
                        self.links.push(Some(l));
                    }
                }
            }
            Some("end") => {
                if let Some(f) = self.fields.pop() {
                    if f.pushed_link {
                        self.links.pop();
                    }
                }
            }
            _ => {}
        }
    }

    /// Footnote/endnote reference: the note is added to the document on first use,
    /// so notes are stored in reading order (IMP-06).
    fn note_ref(&mut self, endnote: bool, id: &str) -> NoteId {
        let key = (endnote, id.to_string());
        if let Some(&n) = self.cx.note_ids.get(&key) {
            return n;
        }
        let blocks = match self.cx.pending_notes.remove(&key) {
            Some(b) => b,
            None => {
                self.cx
                    .out
                    .warn(format!("a note reference points to a missing note ({id})"));
                Vec::new()
            }
        };
        let kind = if endnote {
            NoteKind::Endnote
        } else {
            NoteKind::Footnote
        };
        let n = self.cx.out.doc.add_note(kind, blocks);
        self.cx.note_ids.insert(key, n);
        n
    }

    // ------------------------------------------------------------ drawings (IMP-08)

    fn place_figure(&mut self, p: &mut Para, item: Item) {
        if has_content(&p.runs) {
            p.after.push(item);
        } else {
            p.before.push(item);
        }
    }

    fn text_box(&mut self, x: &mut Xml, p: &mut Para) -> Res<()> {
        let saved = self.breaks;
        self.breaks = false;
        let mut items = Vec::new();
        self.block_content(x, "w:txbxContent", &mut items)?;
        self.breaks = saved;
        if !items.is_empty() && !self.furniture && !self.warned_textbox {
            self.warned_textbox = true;
            self.cx
                .out
                .warn("text box content was placed after the paragraph it is anchored to");
        }
        p.after.extend(items);
        Ok(())
    }

    fn drawing(&mut self, x: &mut Xml, p: &mut Para) -> Res<()> {
        let mut extent_pt = None;
        let (mut descr, mut title) = (String::new(), String::new());
        let mut embed = None;
        let mut text_box = false;
        loop {
            match x.next()? {
                Ev::Start(t) => match t.name.as_str() {
                    "wp:extent" => {
                        extent_pt = t.int("cx").filter(|&v| v > 0).map(|v| v as f64 / 12700.0)
                    }
                    "wp:docPr" => {
                        descr = t.attr("descr").unwrap_or_default().to_string();
                        title = t.attr("title").unwrap_or_default().to_string();
                    }
                    "a:blip" => {
                        embed = t
                            .attr("r:embed")
                            .or_else(|| t.attr("r:link"))
                            .map(str::to_string)
                    }
                    "w:txbxContent" => {
                        text_box = true;
                        self.text_box(x, p)?;
                    }
                    "mc:Fallback" => x.skip()?,
                    _ => {}
                },
                Ev::End(n) if n == "w:drawing" => break,
                Ev::Eof => return Err(fail("document part ends inside a drawing")),
                _ => {}
            }
        }
        if self.furniture {
            return Ok(());
        }
        let alt = if descr.trim().is_empty() {
            title
        } else {
            descr
        };
        match embed {
            Some(rid) => {
                if let Some(item) = self.image(&rid, alt, extent_pt) {
                    self.place_figure(p, item);
                }
            }
            None if !text_box => self
                .cx
                .out
                .warn("a drawing without a picture (chart, diagram or shape) was skipped"),
            None => {}
        }
        Ok(())
    }

    /// Legacy VML pictures (`w:pict`) and OLE objects (`w:object`) with a preview image.
    fn vml(&mut self, x: &mut Xml, p: &mut Para, end: &str) -> Res<()> {
        let mut rid = None;
        let mut width = None;
        let mut alt = String::new();
        loop {
            match x.next()? {
                Ev::Start(t) => match t.name.as_str() {
                    "v:imagedata" => {
                        rid = t
                            .attr("r:id")
                            .or_else(|| t.attr("o:relid"))
                            .map(str::to_string);
                        if let Some(a) = t.attr("o:title") {
                            alt = a.to_string();
                        }
                    }
                    "v:shape" | "v:rect" => {
                        if let Some(s) = t.attr("style") {
                            width = vml_length_pt(s, "width").or(width);
                        }
                        if let Some(a) = t.attr("alt") {
                            alt = a.to_string();
                        }
                    }
                    "w:txbxContent" => self.text_box(x, p)?,
                    "mc:Fallback" => x.skip()?,
                    _ => {}
                },
                Ev::End(n) if n == end => break,
                Ev::Eof => return Err(fail("document part ends inside a picture")),
                _ => {}
            }
        }
        if self.furniture {
            return Ok(());
        }
        if let Some(rid) = rid {
            if let Some(item) = self.image(&rid, alt, width) {
                self.place_figure(p, item);
            }
        }
        Ok(())
    }

    /// Extract an image at original resolution and make a figure block. The width
    /// is stored as minus the extent in points until the source text width is
    /// known (resolved in `docx::finish_figures`).
    fn image(&mut self, rid: &str, alt: String, extent_pt: Option<f64>) -> Option<Item> {
        let rel = self.rels.get(rid)?;
        if rel.external {
            self.cx.out.warn(format!(
                "linked (not embedded) image skipped: {}",
                rel.target
            ));
            return None;
        }
        let path = resolve_path(&self.dir, &rel.target);
        let (asset, w_px) = match self.cx.assets.get(&path) {
            Some(&a) => a,
            None => {
                let bytes = match self.cx.pkg.read(&path) {
                    Ok(Some(b)) => b,
                    _ => {
                        self.cx
                            .out
                            .warn(format!("image missing from the package: {path}"));
                        return None;
                    }
                };
                let (id, w, _h, warn) = add_image(&mut self.cx.out.doc, &path, bytes);
                if let Some(w) = warn {
                    self.cx.out.warn(w);
                }
                self.cx.assets.insert(path, (id, w));
                (id, w)
            }
        };
        let mut b = figure_block(asset, alt, 1.0, prov("docx-style", None, 1.0));
        if let Some(f) = &mut b.figure {
            f.width = match extent_pt {
                Some(pt) => -(pt as f32),
                None => natural_fraction(w_px, &self.cx.out.doc.setup),
            };
        }
        Some(Item {
            block: b,
            hints: Hints {
                explicit: true,
                ..Hints::default()
            },
        })
    }

    // ------------------------------------------------------------ tables (IMP-07)

    fn table(&mut self, x: &mut Xml, out: &mut Vec<Item>) -> Res<()> {
        self.enter()?;
        let saved = self.breaks;
        self.breaks = false;
        let mut grid: Vec<f32> = Vec::new();
        let mut rows: Vec<(bool, Vec<CellB>)> = Vec::new();
        loop {
            match x.next()? {
                Ev::Start(t) => match t.name.as_str() {
                    "w:gridCol" => grid.push(t.int("w:w").unwrap_or(0).max(0) as f32),
                    "w:tr" => {
                        let r = self.row(x)?;
                        rows.push(r);
                    }
                    "w:tblPr" | "w:del" | "w:moveFrom" | "w:sdtPr" => x.skip()?,
                    n if is_change_record(n) => x.skip()?,
                    _ => {}
                },
                Ev::End(n) if n == "w:tbl" => break,
                Ev::Eof => return Err(fail("document part ends inside a table")),
                _ => {}
            }
        }
        self.breaks = saved;
        self.depth -= 1;
        if rows.is_empty() {
            return Ok(());
        }
        let table = build_table(rows, &grid);
        let mut b = block(Role::Table, Vec::new(), prov("docx-style", None, 1.0));
        b.table = Some(Box::new(table));
        out.push(Item {
            block: b,
            hints: Hints {
                explicit: true,
                ..Hints::default()
            },
        });
        Ok(())
    }

    fn row(&mut self, x: &mut Xml) -> Res<(bool, Vec<CellB>)> {
        let mut header = false;
        let mut cells = Vec::new();
        let mut col = 0usize;
        loop {
            match x.next()? {
                Ev::Start(t) => match t.name.as_str() {
                    "w:tblHeader" => header = on(&t),
                    "w:gridBefore" => col += t.int("w:val").unwrap_or(0).clamp(0, 1000) as usize,
                    "w:tc" => {
                        let c = self.cell(x, col)?;
                        col += c.span as usize;
                        cells.push(c);
                    }
                    "w:tblPrEx" | "w:sdtPr" => x.skip()?,
                    n if is_change_record(n) => x.skip()?,
                    _ => {}
                },
                Ev::End(n) if n == "w:tr" => break,
                Ev::Eof => return Err(fail("document part ends inside a table row")),
                _ => {}
            }
        }
        Ok((header, cells))
    }

    fn cell(&mut self, x: &mut Xml, col: usize) -> Res<CellB> {
        let mut c = CellB {
            col,
            span: 1,
            vmerge: VMerge::No,
            blocks: Vec::new(),
        };
        let mut items = Vec::new();
        loop {
            match x.next()? {
                Ev::Start(t) if t.name == "w:tcPr" => loop {
                    match x.next()? {
                        Ev::Start(t) if is_change_record(&t.name) => x.skip()?,
                        Ev::Start(t) if t.name == "w:gridSpan" => {
                            c.span = t.int("w:val").unwrap_or(1).clamp(1, 1000) as u16
                        }
                        Ev::Start(t) if t.name == "w:vMerge" => {
                            c.vmerge = if t.attr("w:val") == Some("restart") {
                                VMerge::Restart
                            } else {
                                VMerge::Continue
                            }
                        }
                        Ev::End(n) if n == "w:tcPr" => break,
                        Ev::Eof => return Err(fail("document part ends inside a table cell")),
                        _ => {}
                    }
                },
                Ev::Start(t) => self.block_start(x, t, &mut items)?,
                Ev::End(n) if n == "w:tc" => break,
                Ev::Eof => return Err(fail("document part ends inside a table cell")),
                _ => {}
            }
        }
        c.blocks = items.into_iter().map(|i| i.block).collect();
        Ok(c)
    }
}

fn page_break_item() -> Item {
    Item {
        block: block(Role::PageBreak, Vec::new(), prov("docx-style", None, 1.0)),
        hints: Hints {
            explicit: true,
            ..Hints::default()
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum VMerge {
    No,
    Restart,
    Continue,
}

struct CellB {
    col: usize,
    span: u16,
    vmerge: VMerge,
    blocks: Vec<Block>,
}

fn cell_blocks(blocks: Vec<Block>) -> Vec<Block> {
    if blocks.is_empty() {
        vec![Block::new(BlockId(0), Role::Paragraph, Vec::new())]
    } else {
        blocks
    }
}

/// Grid cells → model table: `gridSpan` → colspan, `vMerge` → rowspan (continuation
/// cells are removed; any text in them moves to the merged cell).
fn build_table(rows: Vec<(bool, Vec<CellB>)>, grid: &[f32]) -> Table {
    let mut out: Vec<TableRow> = Vec::new();
    let mut origin: HashMap<usize, (usize, usize)> = HashMap::new();
    for (header, cells) in rows {
        let ri = out.len();
        let mut row = Vec::new();
        for c in cells {
            if c.vmerge == VMerge::Continue {
                if let Some(&(r, i)) = origin.get(&c.col) {
                    let o = &mut out[r].cells[i];
                    o.rowspan = o.rowspan.saturating_add(1);
                    let has_text = c.blocks.iter().any(|b| !b.text().trim().is_empty());
                    if has_text {
                        o.blocks.extend(c.blocks);
                    }
                    continue;
                }
            }
            for k in c.col..c.col + c.span as usize {
                origin.remove(&k);
            }
            if c.vmerge != VMerge::No {
                origin.insert(c.col, (ri, row.len()));
            }
            row.push(TableCell {
                blocks: cell_blocks(c.blocks),
                colspan: c.span,
                rowspan: 1,
            });
        }
        out.push(TableRow { cells: row, header });
    }
    let total: f32 = grid.iter().sum();
    let col_widths = if total > 0.0 {
        grid.iter().map(|w| w / total).collect()
    } else {
        Vec::new()
    };
    Table {
        rows: out,
        col_widths,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hyperlink_fields() {
        assert_eq!(
            field_link(" HYPERLINK \"https://example.com/\" \\o \"tip\""),
            Some("https://example.com/".into())
        );
        assert_eq!(field_link("HYPERLINK \\l \"_Toc1\""), Some("#_Toc1".into()));
        assert_eq!(field_link(" PAGE "), None);
    }

    #[test]
    fn vml_lengths() {
        assert_eq!(
            vml_length_pt("position:absolute;width:72pt;height:1in", "width"),
            Some(72.0)
        );
        assert_eq!(vml_length_pt("width:1in", "width"), Some(72.0));
    }
}
