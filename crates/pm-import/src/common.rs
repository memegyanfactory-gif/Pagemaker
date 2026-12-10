//! Helpers shared by the importers: zip access, run building, typed list
//! markers, list numbering, images and the final clean-up every importer runs.

use std::io::{Cursor, Read};

use pm_model::doc::{AssetId, Block, BlockId, Document, Figure, Provenance, Role, Run, StyleSheet};
use pm_model::import::{Flag, ImportError, ImportReport, Imported, SourceKind};
use pm_model::page::PageSetup;

pub(crate) type Res<T> = Result<T, ImportError>;

pub(crate) fn fail(msg: impl Into<String>) -> ImportError {
    ImportError(msg.into())
}

// ---------------------------------------------------------------- zip

/// Largest single zip entry we inflate (guards against zip bombs).
const MAX_ENTRY: u64 = 512 * 1024 * 1024;

/// Read-only view of a zip package (DOCX, ODT).
pub(crate) struct Package<'a> {
    zip: zip::ZipArchive<Cursor<&'a [u8]>>,
}

impl<'a> Package<'a> {
    pub fn open(bytes: &'a [u8]) -> Res<Package<'a>> {
        let zip = zip::ZipArchive::new(Cursor::new(bytes))
            .map_err(|e| fail(format!("not a readable zip package: {e}")))?;
        Ok(Package { zip })
    }

    fn find(&self, name: &str) -> Option<String> {
        let name = name.trim_start_matches('/');
        if self.zip.index_for_name(name).is_some() {
            return Some(name.to_string());
        }
        self.zip
            .file_names()
            .find(|n| n.eq_ignore_ascii_case(name) || n.replace('\\', "/") == name)
            .map(str::to_string)
    }

    pub fn has(&self, name: &str) -> bool {
        self.find(name).is_some()
    }

    /// Bytes of an entry, `None` when it does not exist.
    pub fn read(&mut self, name: &str) -> Res<Option<Vec<u8>>> {
        let Some(name) = self.find(name) else {
            return Ok(None);
        };
        let f = self
            .zip
            .by_name(&name)
            .map_err(|e| fail(format!("cannot read {name}: {e}")))?;
        if f.size() > MAX_ENTRY {
            return Err(fail(format!("{name} is too large")));
        }
        let mut out = Vec::with_capacity(f.size().min(64 << 20) as usize);
        f.take(MAX_ENTRY)
            .read_to_end(&mut out)
            .map_err(|e| fail(format!("cannot inflate {name}: {e}")))?;
        Ok(Some(out))
    }

    /// An XML entry decoded to a string.
    pub fn read_text(&mut self, name: &str) -> Res<Option<String>> {
        Ok(self.read(name)?.map(|b| decode_xml_bytes(&b)))
    }
}

/// XML parts are UTF-8 (sometimes UTF-16 with a BOM).
pub(crate) fn decode_xml_bytes(b: &[u8]) -> String {
    if b.starts_with(&[0xFF, 0xFE]) {
        return encoding_rs::UTF_16LE
            .decode_without_bom_handling(&b[2..])
            .0
            .into_owned();
    }
    if b.starts_with(&[0xFE, 0xFF]) {
        return encoding_rs::UTF_16BE
            .decode_without_bom_handling(&b[2..])
            .0
            .into_owned();
    }
    let b = b.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(b);
    String::from_utf8_lossy(b).into_owned()
}

/// Join a relationship target onto the directory of the part that owns it.
pub(crate) fn resolve_path(base_dir: &str, target: &str) -> String {
    let target = target.replace('\\', "/");
    let mut parts: Vec<&str> = if target.starts_with('/') {
        Vec::new()
    } else {
        base_dir.split('/').filter(|s| !s.is_empty()).collect()
    };
    for seg in target.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

pub(crate) fn dir_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

// ---------------------------------------------------------------- names

/// File name without directories and extension.
pub(crate) fn file_stem(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = match base.rfind('.') {
        Some(i) if i > 0 => &base[..i],
        _ => base,
    };
    stem.to_string()
}

pub(crate) fn extension(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match base.rfind('.') {
        Some(i) => base[i + 1..].to_ascii_lowercase(),
        None => String::new(),
    }
}

// ---------------------------------------------------------------- blocks

pub(crate) fn prov(by: &str, source_style: Option<&str>, confidence: f32) -> Option<Provenance> {
    Some(Provenance {
        labelled_by: Some(by.to_string()),
        source_style: source_style.map(str::to_string),
        confidence: Some(confidence),
        ..Provenance::default()
    })
}

pub(crate) fn block(role: Role, runs: Vec<Run>, p: Option<Provenance>) -> Block {
    let mut b = Block::new(BlockId(0), role, runs);
    b.prov = p;
    b
}

fn same_format(a: &Run, b: &Run) -> bool {
    a.note.is_none()
        && b.note.is_none()
        && a.emphasis == b.emphasis
        && a.link == b.link
        && a.char_style == b.char_style
}

/// Append a run, merging it into the previous one when the formatting matches.
pub(crate) fn push_run(runs: &mut Vec<Run>, run: Run) {
    if run.text.is_empty() && run.note.is_none() {
        return;
    }
    if let Some(last) = runs.last_mut() {
        if same_format(last, &run) {
            last.text.push_str(&run.text);
            return;
        }
    }
    runs.push(run);
}

/// Trim whitespace at both ends of a paragraph and drop empty runs.
pub(crate) fn trim_runs(runs: &mut Vec<Run>) {
    while let Some(r) = runs.first_mut() {
        if r.note.is_some() {
            break;
        }
        let t = r.text.trim_start();
        if t.is_empty() {
            runs.remove(0);
        } else {
            r.text = t.to_string();
            break;
        }
    }
    while let Some(r) = runs.last_mut() {
        if r.note.is_some() {
            break;
        }
        let t = r.text.trim_end();
        if t.is_empty() {
            runs.pop();
        } else {
            r.text.truncate(t.len());
            break;
        }
    }
}

pub(crate) fn runs_text(runs: &[Run]) -> String {
    runs.iter().map(|r| r.text.as_str()).collect()
}

pub(crate) fn has_content(runs: &[Run]) -> bool {
    runs.iter()
        .any(|r| r.note.is_some() || !r.text.trim().is_empty())
}

/// Remove the first `n` bytes of text from a run list (used to strip typed markers).
pub(crate) fn strip_prefix_bytes(runs: &mut Vec<Run>, mut n: usize) {
    while n > 0 && !runs.is_empty() {
        let r = &mut runs[0];
        if r.note.is_some() {
            break;
        }
        if r.text.len() <= n {
            n -= r.text.len();
            runs.remove(0);
        } else {
            let mut cut = n;
            while !r.text.is_char_boundary(cut) {
                cut += 1;
            }
            r.text.drain(..cut);
            n = 0;
        }
    }
    trim_runs(runs);
}

// ---------------------------------------------------------------- typed lists (IMP-10, IMP-12)

/// A list marker typed by hand at the start of a paragraph.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Marker {
    pub ordered: bool,
    /// Number the marker stands for (1 for "a)", 4 for "iv.").
    pub value: Option<u32>,
    /// Bytes of marker plus the whitespace after it.
    pub len: usize,
}

fn roman(s: &str) -> Option<u32> {
    if s.is_empty() || s.len() > 6 {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    let val = |c| match c {
        'i' => Some(1),
        'v' => Some(5),
        'x' => Some(10),
        'l' => Some(50),
        _ => None,
    };
    let digits: Option<Vec<u32>> = lower.chars().map(val).collect();
    let d = digits?;
    let mut total = 0i64;
    for (i, &v) in d.iter().enumerate() {
        if d.get(i + 1).is_some_and(|&n| n > v) {
            total -= v as i64;
        } else {
            total += v as i64;
        }
    }
    (total > 0).then_some(total as u32)
}

/// Detect "1.", "2)", "(3)", "a)", "iv.", "•", "-", "*" followed by a space or tab.
/// An em dash is not a marker: in prose it opens an attribution ("— Anon.")
/// or a line of dialogue.
pub(crate) fn typed_marker(text: &str) -> Option<Marker> {
    let t = text;
    let after = |marker_len: usize| -> Option<usize> {
        let rest = &t[marker_len..];
        let ws = rest.len() - rest.trim_start_matches([' ', '\t', '\u{a0}']).len();
        // Needs whitespace, then some text.
        (ws > 0 && rest.trim().chars().next().is_some()).then_some(marker_len + ws)
    };
    let first = t.chars().next()?;
    if matches!(
        first,
        '•' | '◦' | '▪' | '‣' | '●' | '○' | '■' | '□' | '➢' | '►' | '✓' | '–' | '·'
    ) || first == '-'
        || first == '*'
        || first == '+'
    {
        let len = after(first.len_utf8())?;
        return Some(Marker {
            ordered: false,
            value: None,
            len,
        });
    }
    // Ordered: optional "(", token, then "." or ")".
    let (open, body) = match t.strip_prefix('(') {
        Some(rest) => (1, rest),
        None => (0, t),
    };
    let tok_len = body
        .char_indices()
        .find(|(_, c)| !c.is_ascii_alphanumeric())
        .map_or(body.len(), |(i, _)| i);
    if tok_len == 0 || tok_len > 6 {
        return None;
    }
    let tok = &body[..tok_len];
    let close = body[tok_len..].chars().next()?;
    if !(close == '.' || close == ')') || (open == 1 && close != ')') {
        return None;
    }
    let value = if tok.chars().all(|c| c.is_ascii_digit()) {
        if tok.len() > 3 {
            return None;
        }
        tok.parse::<u32>().ok()
    } else if let Some(r) = roman(tok).filter(|_| tok.len() > 1 || close == ')') {
        Some(r)
    } else if tok.len() == 1 {
        let c = tok.chars().next()?;
        // "A. Smith" is far more often a name than a list item; accept capitals only with ")".
        if c.is_ascii_lowercase() || close == ')' {
            Some(c.to_ascii_lowercase() as u32 - 'a' as u32 + 1)
        } else {
            return None;
        }
    } else {
        return None;
    };
    // Single-letter roman numerals ("i.") are treated as letters above.
    let len = after(open + tok_len + 1)?;
    Some(Marker {
        ordered: true,
        value,
        len,
    })
}

/// Set `list_start` where an ordered list does not simply continue counting: the
/// first item of a list that starts at a number other than 1, and an item that
/// restarts (or jumps) mid-run. `values[i]` is the number item `i` shows.
pub(crate) fn fix_list_starts(blocks: &mut [Block], values: &[Option<u32>]) {
    let mut last: [Option<u32>; 10] = [None; 10];
    for (i, b) in blocks.iter_mut().enumerate() {
        match b.role {
            Role::ListItem { level, ordered } => {
                let l = (level.clamp(1, 9)) as usize;
                for slot in last.iter_mut().skip(l + 1) {
                    *slot = None;
                }
                if ordered {
                    let v = values.get(i).copied().flatten();
                    let naive = last[l].map_or(1, |n| n + 1);
                    if let Some(v) = v {
                        if v != naive {
                            b.list_start = Some(v);
                        }
                        last[l] = Some(v);
                    } else {
                        last[l] = Some(naive);
                    }
                } else {
                    last[l] = None;
                }
            }
            _ => last = [None; 10],
        }
    }
}

// ---------------------------------------------------------------- images (IMP-08)

/// MIME type from magic bytes, falling back to the file extension.
pub(crate) fn image_mime(bytes: &[u8], name: &str) -> &'static str {
    if bytes.starts_with(b"\x89PNG") {
        "image/png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF8") {
        "image/gif"
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else if bytes.starts_with(b"II*\0") || bytes.starts_with(b"MM\0*") {
        "image/tiff"
    } else if bytes.starts_with(b"BM") && extension(name) == "bmp" {
        "image/bmp"
    } else {
        match extension(name).as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "gif" => "image/gif",
            "bmp" => "image/bmp",
            "tif" | "tiff" => "image/tiff",
            "webp" => "image/webp",
            "svg" => "image/svg+xml",
            "emf" => "image/emf",
            "wmf" => "image/wmf",
            _ => "application/octet-stream",
        }
    }
}

/// Add an image asset; the pixel size comes from the image header. Returns the
/// asset and a warning when the size could not be read.
pub(crate) fn add_image(
    doc: &mut Document,
    name: &str,
    bytes: Vec<u8>,
) -> (AssetId, u32, u32, Option<String>) {
    let mime = image_mime(&bytes, name);
    let (w, h, warn) = match imagesize::blob_size(&bytes) {
        Ok(s) => (s.width as u32, s.height as u32, None),
        Err(_) => (
            0,
            0,
            Some(format!(
                "image {name} ({mime}) has an unsupported format; it is kept but may not display"
            )),
        ),
    };
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name).to_string();
    let id = doc.add_asset(base, mime, bytes, w, h);
    (id, w, h, warn)
}

/// The text column width in points for a page setup.
pub(crate) fn column_width(setup: &PageSetup) -> f64 {
    let cols = setup.columns.max(1) as f64;
    let w = setup.size.width.0 - setup.margins.left.0 - setup.margins.right.0;
    ((w - setup.gutter.0 * (cols - 1.0)) / cols).max(1.0)
}

/// A figure block. `width` is the fraction of the column measure.
pub(crate) fn figure_block(
    asset: AssetId,
    alt: String,
    width: f32,
    p: Option<Provenance>,
) -> Block {
    let mut b = block(Role::Figure, Vec::new(), p);
    b.figure = Some(Figure {
        asset,
        alt,
        width: if width.is_finite() && width > 0.0 {
            width.min(1.0)
        } else {
            1.0
        },
    });
    b
}

/// Width fraction of an image with a natural pixel size shown at 96 dpi.
pub(crate) fn natural_fraction(w_px: u32, setup: &PageSetup) -> f32 {
    if w_px == 0 {
        return 1.0;
    }
    ((w_px as f64 * 0.75) / column_width(setup)).min(1.0) as f32
}

// ---------------------------------------------------------------- finishing

/// Visit every block (stories, table cells, notes) mutably.
pub(crate) fn for_each_block_mut(doc: &mut Document, f: &mut impl FnMut(&mut Block)) {
    fn walk(b: &mut Block, f: &mut impl FnMut(&mut Block)) {
        f(b);
        if let Some(t) = &mut b.table {
            for c in t.rows.iter_mut().flat_map(|r| r.cells.iter_mut()) {
                for cb in &mut c.blocks {
                    walk(cb, f);
                }
            }
        }
    }
    for s in &mut doc.stories {
        for b in &mut s.blocks {
            walk(b, f);
        }
    }
    for n in &mut doc.notes {
        for b in &mut n.blocks {
            walk(b, f);
        }
    }
}

/// Collects the document while an importer runs, then finishes it.
pub(crate) struct Out {
    pub doc: Document,
    pub story: pm_model::doc::StoryId,
    pub report: ImportReport,
    /// Flags by index into the story's blocks (IDs are only final at the end).
    pub flags: Vec<(usize, String)>,
}

impl Out {
    pub fn new(setup: PageSetup, styles: StyleSheet, file_name: &str) -> Out {
        let mut doc = Document::new(setup, styles);
        doc.meta.source = file_name.to_string();
        let story = doc.add_story();
        Out {
            doc,
            story,
            report: ImportReport::default(),
            flags: Vec::new(),
        }
    }

    pub fn blocks(&self) -> &Vec<Block> {
        &self.doc.stories[0].blocks
    }

    pub fn push(&mut self, b: Block) -> usize {
        self.doc.push(self.story, b);
        self.blocks().len() - 1
    }

    pub fn warn(&mut self, w: impl Into<String>) {
        let w = w.into();
        if !self.report.warnings.contains(&w) {
            self.report.warnings.push(w);
        }
    }

    /// Final clean-up shared by every importer: soft line breaks become spaces
    /// outside code, IDs are assigned, the title is filled in and the report counted.
    pub fn finish(mut self, kind: SourceKind, file_name: &str) -> Imported {
        for_each_block_mut(&mut self.doc, &mut |b| {
            if b.role != Role::Code {
                for r in &mut b.runs {
                    if r.text.contains('\n') {
                        r.text = r.text.replace('\n', " ");
                    }
                }
            }
        });
        self.doc.assign_ids();
        if self.doc.meta.title.trim().is_empty() {
            let h1 = self
                .blocks()
                .iter()
                .find(|b| b.role == Role::Heading(1))
                .map(|b| b.text().trim().to_string())
                .filter(|t| !t.is_empty());
            self.doc.meta.title = h1.unwrap_or_else(|| file_stem(file_name));
        }
        self.doc.meta.title = self.doc.meta.title.trim().to_string();
        let ids: Vec<BlockId> = self.blocks().iter().map(|b| b.id).collect();
        for (i, reason) in self.flags {
            if let Some(&block) = ids.get(i) {
                self.report.flags.push(Flag { block, reason });
            }
        }
        self.report.count(&self.doc);
        Imported {
            doc: self.doc,
            kind,
            report: self.report,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers() {
        let m = typed_marker("1. First").unwrap();
        assert!(m.ordered);
        assert_eq!(m.value, Some(1));
        assert_eq!(&"1. First"[m.len..], "First");
        assert_eq!(typed_marker("a) x").unwrap().value, Some(1));
        assert_eq!(typed_marker("iv. x").unwrap().value, Some(4));
        assert_eq!(typed_marker("(3) x").unwrap().value, Some(3));
        assert!(!typed_marker("• bullet").unwrap().ordered);
        assert!(!typed_marker("-\titem").unwrap().ordered);
        assert!(typed_marker("A. Smith wrote").is_none());
        assert!(typed_marker("1999. That year").is_none());
        assert!(typed_marker("-5 degrees").is_none());
        // An em dash starts an attribution or a line of dialogue, not a list.
        assert!(typed_marker("\u{2014} Martin Buber").is_none());
        assert!(typed_marker("e.g. this").is_none());
        assert!(typed_marker("Hello world").is_none());
    }

    #[test]
    fn paths() {
        assert_eq!(
            resolve_path("word", "media/image1.png"),
            "word/media/image1.png"
        );
        assert_eq!(
            resolve_path("word", "../customXml/item.xml"),
            "customXml/item.xml"
        );
        assert_eq!(
            resolve_path("word", "/word/media/a.png"),
            "word/media/a.png"
        );
        assert_eq!(file_stem("C:\\docs\\My Book.final.docx"), "My Book.final");
    }

    #[test]
    fn list_starts() {
        let li = |o| {
            Block::new(
                BlockId(0),
                Role::ListItem {
                    level: 1,
                    ordered: o,
                },
                vec![],
            )
        };
        let mut v = vec![li(true), li(true), li(true), li(true)];
        fix_list_starts(&mut v, &[Some(5), Some(6), Some(1), Some(2)]);
        assert_eq!(v[0].list_start, Some(5));
        assert_eq!(v[1].list_start, None);
        assert_eq!(v[2].list_start, Some(1));
        assert_eq!(v[3].list_start, None);
    }
}
