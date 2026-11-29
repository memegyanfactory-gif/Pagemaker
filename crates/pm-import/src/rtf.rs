//! Minimal in-house RTF reader: paragraphs, bold/italic/underline/strike,
//! super/subscript, small caps, `\line`, `\tab`, `\page`, Unicode `\uN` escapes,
//! code pages, headings from the style sheet or `\outlinelevel`, simple lists,
//! tables (`\cell` / `\row`), footnotes, headers/footers, `HYPERLINK` fields.
//! Destinations such as `\fonttbl`, `\colortbl`, `\info`, `\pict` are skipped.

use std::collections::HashMap;
use std::mem::take;

use pm_model::doc::{
    Block, BlockId, Emphasis, NoteKind, Role, Run, StyleSheet, Table, TableCell, TableRow,
};
use pm_model::import::{ImportError, Imported, SourceKind};
use pm_model::page::PageSetup;

use crate::common::{block, fail, has_content, prov, push_run, trim_runs, Out};
use crate::docx::heading_level_from_name;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Dest {
    Body,
    Skip,
    Note,
    Header,
    Footer,
    ListText,
    FldInst,
    Style,
}

#[derive(Debug, Clone)]
struct G {
    em: Emphasis,
    uc: u32,
    dest: Dest,
    /// This group opened a destination (note, header…) that must be closed with it.
    root: bool,
    link: Option<String>,
}

impl Default for G {
    fn default() -> Self {
        G {
            em: Emphasis::default(),
            uc: 1,
            dest: Dest::Body,
            root: false,
            link: None,
        }
    }
}

fn skip_dest(w: &str) -> bool {
    matches!(
        w,
        "fonttbl"
            | "colortbl"
            | "info"
            | "pict"
            | "objdata"
            | "themedata"
            | "colorschememapping"
            | "latentstyles"
            | "datastore"
            | "xmlnstbl"
            | "listtable"
            | "listoverridetable"
            | "rsidtbl"
            | "generator"
            | "mmathPr"
            | "revtbl"
            | "filetbl"
            | "pgdsctbl"
            | "bkmkstart"
            | "bkmkend"
            | "xe"
            | "tc"
            | "template"
            | "docvar"
            | "userprops"
            | "wgrffmtfilter"
            | "fchars"
            | "lchars"
            | "pnseclvl"
            | "panose"
            | "falt"
            | "fontemb"
            | "fontfile"
            | "annotation"
            | "atnid"
            | "atnauthor"
            | "atndate"
            | "atnref"
            | "atrfstart"
            | "atrfend"
            | "nonshppict"
            | "shppict"
            | "sp"
            | "sn"
            | "sv"
            | "passwordhash"
            | "blipuid"
            | "factoidname"
            | "ftnsep"
            | "ftnsepc"
            | "aftnsep"
            | "aftnsepc"
    )
}

fn codepage(n: i32) -> &'static encoding_rs::Encoding {
    use encoding_rs::*;
    match n {
        874 => WINDOWS_874,
        932 => SHIFT_JIS,
        936 => GBK,
        949 => EUC_KR,
        950 => BIG5,
        1250 => WINDOWS_1250,
        1251 => WINDOWS_1251,
        1253 => WINDOWS_1253,
        1254 => WINDOWS_1254,
        1255 => WINDOWS_1255,
        1256 => WINDOWS_1256,
        1257 => WINDOWS_1257,
        1258 => WINDOWS_1258,
        10000 => MACINTOSH,
        65001 => UTF_8,
        _ => WINDOWS_1252,
    }
}

struct R {
    out: Out,
    stack: Vec<G>,
    g: G,
    enc: &'static encoding_rs::Encoding,
    pending: Vec<u8>,
    skip_chars: u32,
    group_start: bool,
    star: bool,
    // paragraph
    runs: Vec<Run>,
    style: i32,
    outline: Option<u8>,
    intbl: bool,
    list: Option<u8>,
    list_text: String,
    // table
    rows: Vec<TableRow>,
    cells: Vec<TableCell>,
    cell_blocks: Vec<Block>,
    // destinations
    note_paras: Vec<Block>,
    body_runs_saved: Vec<Run>,
    furniture: String,
    fld_inst: String,
    field_link: Option<String>,
    style_names: HashMap<i32, String>,
    style_num: Option<i32>,
    style_name: String,
    blocks: Vec<Block>,
    warned_pict: bool,
}

impl R {
    fn flush_bytes(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let bytes = take(&mut self.pending);
        let s = self.enc.decode_without_bom_handling(&bytes).0.into_owned();
        self.emit(&s);
    }

    fn emit(&mut self, s: &str) {
        match self.g.dest {
            Dest::Body | Dest::Note => {
                let run = Run {
                    text: s.to_string(),
                    emphasis: self.g.em,
                    link: self.g.link.clone(),
                    ..Run::default()
                };
                push_run(&mut self.runs, run);
            }
            Dest::Header | Dest::Footer => self.furniture.push_str(s),
            Dest::ListText => self.list_text.push_str(s),
            Dest::FldInst => self.fld_inst.push_str(s),
            Dest::Style => self.style_name.push_str(s),
            Dest::Skip => {}
        }
    }

    fn para_role(&self) -> Role {
        if let Some(l) = self.outline {
            return Role::Heading((l + 1).min(6));
        }
        if let Some(name) = self.style_names.get(&self.style) {
            if let Some(l) = heading_level_from_name(name, "") {
                return Role::Heading(l);
            }
        }
        if self.list.is_some() || !self.list_text.trim().is_empty() {
            let ordered = self.list_text.chars().any(|c| c.is_alphanumeric());
            return Role::ListItem {
                level: self.list.unwrap_or(0).saturating_add(1).min(9),
                ordered,
            };
        }
        Role::Paragraph
    }

    fn flush_table(&mut self) {
        self.end_row();
        if !self.rows.is_empty() {
            let mut b = Block::new(BlockId(0), Role::Table, Vec::new());
            b.prov = prov("rtf", None, 0.9);
            b.table = Some(Box::new(Table {
                rows: take(&mut self.rows),
                col_widths: Vec::new(),
            }));
            self.blocks.push(b);
        }
    }

    /// `\par`: end of a paragraph in the body, a cell or a note.
    fn par(&mut self) {
        self.flush_bytes();
        let mut runs = take(&mut self.runs);
        trim_runs(&mut runs);
        let content = has_content(&runs);
        match self.g.dest {
            Dest::Note => {
                if content {
                    self.note_paras
                        .push(block(Role::Paragraph, runs, prov("rtf", None, 0.9)));
                }
            }
            Dest::Body if self.intbl => {
                if content {
                    self.cell_blocks
                        .push(block(Role::Paragraph, runs, prov("rtf", None, 0.9)));
                }
            }
            Dest::Body => {
                self.flush_table();
                if content {
                    let role = self.para_role();
                    let src = self.style_names.get(&self.style).cloned();
                    self.blocks
                        .push(block(role, runs, prov("rtf", src.as_deref(), 0.85)));
                }
            }
            Dest::Header | Dest::Footer => self.furniture.push('\n'),
            _ => {}
        }
        self.list_text.clear();
    }

    fn cell(&mut self) {
        let was = self.intbl;
        self.intbl = true;
        self.par();
        self.intbl = was;
        let mut blocks = take(&mut self.cell_blocks);
        if blocks.is_empty() {
            blocks.push(Block::new(BlockId(0), Role::Paragraph, Vec::new()));
        }
        self.cells.push(TableCell {
            blocks,
            colspan: 1,
            rowspan: 1,
        });
    }

    fn end_row(&mut self) {
        if !self.cell_blocks.is_empty() {
            self.cell();
        }
        if !self.cells.is_empty() {
            let cells = take(&mut self.cells);
            self.rows.push(TableRow {
                cells,
                header: false,
            });
        }
    }

    fn open_group(&mut self) {
        self.flush_bytes();
        self.stack.push(self.g.clone());
        self.g.root = false;
        self.group_start = true;
        self.skip_chars = 0;
        if self.g.dest == Dest::Style {
            self.style_num = None;
            self.style_name.clear();
        }
    }

    fn close_group(&mut self) {
        self.flush_bytes();
        self.skip_chars = 0;
        let closing = self.g.clone();
        let parent = self.stack.pop().unwrap_or_default();
        if closing.dest == Dest::Style && parent.dest == Dest::Style {
            let num = self.style_num.take().unwrap_or(0);
            let name = self
                .style_name
                .trim()
                .trim_end_matches(';')
                .trim()
                .to_string();
            if !name.is_empty() {
                self.style_names.entry(num).or_insert(name);
            }
            self.style_name.clear();
        }
        if closing.root {
            match closing.dest {
                Dest::Note => {
                    let mut runs = take(&mut self.runs);
                    trim_runs(&mut runs);
                    if has_content(&runs) {
                        self.note_paras
                            .push(block(Role::Paragraph, runs, prov("rtf", None, 0.9)));
                    }
                    let paras = take(&mut self.note_paras);
                    let id = self.out.doc.add_note(NoteKind::Footnote, paras);
                    self.runs = take(&mut self.body_runs_saved);
                    push_run(&mut self.runs, Run::note_ref(id));
                }
                Dest::Header | Dest::Footer => {
                    let text = take(&mut self.furniture)
                        .lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .collect::<Vec<_>>()
                        .join("\n");
                    if !text.is_empty() {
                        let list = if closing.dest == Dest::Footer {
                            &mut self.out.doc.furniture.footers
                        } else {
                            &mut self.out.doc.furniture.headers
                        };
                        if !list.contains(&text) {
                            list.push(text);
                        }
                    }
                }
                Dest::FldInst => {
                    self.field_link = crate::docx::field_link(&take(&mut self.fld_inst));
                }
                _ => {}
            }
        }
        self.g = parent;
        self.group_start = false;
    }

    fn set_dest(&mut self, d: Dest) {
        self.g.dest = d;
        self.g.root = true;
    }

    fn word(&mut self, w: &str, n: Option<i32>) {
        let first = self.group_start;
        self.group_start = false;
        let star = take(&mut self.star);
        if self.g.dest == Dest::Skip {
            return;
        }
        if first {
            let d = match w {
                "footnote" => Some(Dest::Note),
                "header" | "headerl" | "headerr" | "headerf" => Some(Dest::Header),
                "footer" | "footerl" | "footerr" | "footerf" => Some(Dest::Footer),
                "listtext" | "pntext" => Some(Dest::ListText),
                "fldinst" => Some(Dest::FldInst),
                "stylesheet" => Some(Dest::Style),
                "fldrslt" => {
                    self.g.link = self.field_link.take();
                    None
                }
                "pict" => {
                    if !self.warned_pict {
                        self.warned_pict = true;
                        self.out
                            .warn("pictures embedded in RTF are not imported yet");
                    }
                    Some(Dest::Skip)
                }
                _ if skip_dest(w) => Some(Dest::Skip),
                _ if star => Some(Dest::Skip),
                _ => None,
            };
            if let Some(d) = d {
                if d == Dest::Note {
                    if self.g.dest != Dest::Body {
                        self.set_dest(Dest::Skip);
                        return;
                    }
                    self.body_runs_saved = take(&mut self.runs);
                    self.note_paras.clear();
                }
                if d == Dest::FldInst {
                    self.fld_inst.clear();
                }
                self.set_dest(d);
                return;
            }
        }
        let on = n.is_none_or(|v| v != 0);
        let e = &mut self.g.em;
        match w {
            "par" => self.par(),
            "sect" => self.par(),
            "line" => self.emit("\n"),
            "tab" => self.emit("\t"),
            "page" => {
                if self.g.dest == Dest::Body && !self.intbl {
                    self.par();
                    self.flush_table();
                    self.blocks
                        .push(block(Role::PageBreak, Vec::new(), prov("rtf", None, 1.0)));
                }
            }
            "pard" => {
                self.style = 0;
                self.outline = None;
                self.intbl = false;
                self.list = None;
            }
            "plain" => *e = Emphasis::default(),
            "b" => e.bold = on,
            "i" => e.italic = on,
            "ul" | "uld" | "uldb" | "uldash" | "ulw" | "ulth" | "ulwave" | "uldashd" => {
                e.underline = on
            }
            "ulnone" => e.underline = false,
            "strike" | "striked" => e.strike = on,
            "super" => {
                e.superscript = on;
                e.subscript = false;
            }
            "sub" => {
                e.subscript = on;
                e.superscript = false;
            }
            "nosupersub" => {
                e.superscript = false;
                e.subscript = false;
            }
            "scaps" => e.small_caps = on,
            "s" => {
                if self.g.dest == Dest::Style {
                    self.style_num = n;
                } else {
                    self.style = n.unwrap_or(0);
                }
            }
            "cs" | "ds" | "ts" => {
                if self.g.dest == Dest::Style {
                    // Character/section/table styles are not paragraph styles.
                    self.style_num = Some(-1 - n.unwrap_or(0).abs());
                }
            }
            "outlinelevel" => self.outline = n.map(|v| v.clamp(0, 9) as u8).filter(|&v| v < 9),
            "ls" => self.list = Some(self.list.unwrap_or(0)),
            "ilvl" => {
                self.list = Some(n.unwrap_or(0).clamp(0, 8) as u8);
            }
            "intbl" => self.intbl = true,
            "cell" | "nestcell" => {
                if self.g.dest == Dest::Body {
                    self.cell();
                }
            }
            "row" | "nestrow" => {
                if self.g.dest == Dest::Body {
                    self.end_row();
                }
            }
            "uc" => self.g.uc = n.unwrap_or(1).clamp(0, 10) as u32,
            "u" => {
                if let Some(v) = n {
                    let code = if v < 0 { v + 65536 } else { v } as u32;
                    if let Some(c) = char::from_u32(code) {
                        self.emit(&c.to_string());
                    }
                    self.skip_chars = self.g.uc;
                }
            }
            "ansicpg" => {
                if let Some(v) = n {
                    self.enc = codepage(v);
                }
            }
            "emdash" => self.emit("—"),
            "endash" => self.emit("–"),
            "bullet" => self.emit("•"),
            "lquote" => self.emit("‘"),
            "rquote" => self.emit("’"),
            "ldblquote" => self.emit("“"),
            "rdblquote" => self.emit("”"),
            "emspace" => self.emit("\u{2003}"),
            "enspace" => self.emit("\u{2002}"),
            _ => {}
        }
    }
}

pub(crate) fn import(
    bytes: &[u8],
    file_name: &str,
    setup: PageSetup,
    styles: StyleSheet,
) -> Result<Imported, ImportError> {
    let start = bytes
        .iter()
        .position(|&c| !c.is_ascii_whitespace())
        .unwrap_or(bytes.len());
    let b = &bytes[start..];
    if !b.starts_with(b"{\\rtf") {
        return Err(fail("not an RTF file"));
    }
    let mut r = R {
        out: Out::new(setup, styles, file_name),
        stack: Vec::new(),
        g: G::default(),
        enc: encoding_rs::WINDOWS_1252,
        pending: Vec::new(),
        skip_chars: 0,
        group_start: false,
        star: false,
        runs: Vec::new(),
        style: 0,
        outline: None,
        intbl: false,
        list: None,
        list_text: String::new(),
        rows: Vec::new(),
        cells: Vec::new(),
        cell_blocks: Vec::new(),
        note_paras: Vec::new(),
        body_runs_saved: Vec::new(),
        furniture: String::new(),
        fld_inst: String::new(),
        field_link: None,
        style_names: HashMap::new(),
        style_num: None,
        style_name: String::new(),
        blocks: Vec::new(),
        warned_pict: false,
    };
    let mut i = 0;
    let mut depth = 0usize;
    while i < b.len() {
        let c = b[i];
        match c {
            b'{' => {
                depth += 1;
                if depth > 2000 {
                    return Err(fail("RTF groups nested too deeply"));
                }
                r.open_group();
                i += 1;
            }
            b'}' => {
                if depth == 0 {
                    break;
                }
                depth -= 1;
                r.close_group();
                i += 1;
                if depth == 0 {
                    break;
                }
            }
            b'\\' => {
                let Some(&n) = b.get(i + 1) else { break };
                if n.is_ascii_alphabetic() {
                    let ws = i + 1;
                    let mut j = ws;
                    while j < b.len() && b[j].is_ascii_alphabetic() && j - ws < 32 {
                        j += 1;
                    }
                    let word = std::str::from_utf8(&b[ws..j]).unwrap_or("").to_string();
                    let ns = j;
                    if j < b.len() && (b[j] == b'-' || b[j].is_ascii_digit()) {
                        j += 1;
                        while j < b.len() && b[j].is_ascii_digit() && j - ns < 11 {
                            j += 1;
                        }
                    }
                    let num = std::str::from_utf8(&b[ns..j])
                        .ok()
                        .and_then(|s| s.parse::<i64>().ok())
                        .map(|v| v.clamp(i32::MIN as i64, i32::MAX as i64) as i32);
                    if j < b.len() && b[j] == b' ' {
                        j += 1;
                    }
                    i = j;
                    if word == "bin" {
                        let n = num.unwrap_or(0).max(0) as usize;
                        r.group_start = false;
                        i = i.saturating_add(n).min(b.len());
                        continue;
                    }
                    r.flush_bytes();
                    r.word(&word, num);
                } else {
                    i += 2;
                    match n {
                        b'\'' => {
                            let hex = b.get(i..i + 2).and_then(|h| std::str::from_utf8(h).ok());
                            if let Some(v) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                                i += 2;
                                if r.skip_chars > 0 {
                                    r.skip_chars -= 1;
                                } else {
                                    r.pending.push(v);
                                }
                            }
                            r.group_start = false;
                        }
                        b'*' => r.star = true,
                        _ => {
                            r.group_start = false;
                            if r.skip_chars > 0 {
                                r.skip_chars -= 1;
                                continue;
                            }
                            r.flush_bytes();
                            match n {
                                b'\\' | b'{' | b'}' => r.emit(&(n as char).to_string()),
                                b'~' => r.emit("\u{a0}"),
                                b'-' => r.emit("\u{ad}"),
                                b'_' => r.emit("\u{2011}"),
                                b'\n' | b'\r' => r.par(),
                                b'\t' => r.emit("\t"),
                                _ => {}
                            }
                        }
                    }
                }
            }
            b'\r' | b'\n' => i += 1,
            _ => {
                r.group_start = false;
                if r.skip_chars > 0 {
                    r.skip_chars -= 1;
                } else if r.g.dest != Dest::Skip {
                    r.pending.push(c);
                }
                i += 1;
            }
        }
    }
    if depth > 0 {
        r.out
            .warn("the RTF file is truncated; text up to the cut was imported");
        while !r.stack.is_empty() {
            r.close_group();
        }
    }
    r.g.dest = Dest::Body;
    r.par();
    r.flush_table();
    let mut out = r.out;
    for b in r.blocks {
        out.push(b);
    }
    Ok(out.finish(SourceKind::Rtf, file_name))
}
