//! PDF importer (F-07, IMP-13 … IMP-20): reads a PDF with a pure-Rust parser and
//! rebuilds a clean semantic [`Document`] — headings, paragraphs, lists, captions,
//! code, figures and footnotes — so the text can re-flow at any page size.
//!
//! Pipeline:
//! 1. [`interp`] — content streams → positioned glyphs with font, size, colour,
//!    marked-content IDs; image placements (IMP-13, IMP-16).
//! 2. [`geom`] — glyphs → words → lines; columns from an x-coverage histogram;
//!    lines → blocks; first-pass reading order (IMP-14).
//! 3. [`tags`] — tagged-PDF structure tree for roles and order (IMP-15).
//! 4. [`rules`] — running heads/feet and folios (IMP-17), body size and heading
//!    levels, lists, captions, code, footnotes (IMP-19), image-only pages (IMP-20).
//! 5. [`build`] — paragraphs joined across lines, columns and pages with
//!    de-hyphenation (IMP-18), inline emphasis, provenance and flags.
//!
//! Everything here is 100% Rust; no PDFium or other C library is involved.

use std::collections::HashMap;

use hayro_syntax::object::ObjectIdentifier;
use hayro_syntax::{LoadPdfError, Pdf};
use pm_model::doc::StyleSheet;
use pm_model::import::{ImportError, Imported};
use pm_model::page::PageSetup;

mod build;
mod geom;
mod images;
mod interp;
mod rules;
mod tables;
mod tags;

use geom::{GBlock, Line};
use interp::{FontInfo, RawImage};
use tags::TagRole;

/// What the rules think a block is (a hint for the review panel and the AI pass).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockKind {
    Body,
    Heading(u8),
    ListItem {
        level: u8,
        ordered: bool,
    },
    Caption,
    Code,
    Footnote,
    Figure,
    /// A ruled table (IMP-34).
    Table,
    /// Running header (removed from the body).
    Header,
    /// Running footer (removed from the body).
    Footer,
    /// Folio / page number (removed from the body).
    PageNumber,
}

/// A block of text (or an image) on a page, in first-pass reading order.
#[derive(Debug, Clone, PartialEq)]
pub struct PdfBlock {
    pub text: String,
    /// x, y, width, height in points; top-left origin, y down.
    pub bbox: [f32; 4],
    /// Dominant font size (character-weighted), points.
    pub font_size: f32,
    pub bold: bool,
    pub italic: bool,
    pub font_name: String,
    /// sRGB fill colour of the first word.
    pub color: [u8; 3],
    pub lines: usize,
    pub kind: BlockKind,
    /// Column index on the page; `None` when the block spans columns.
    pub column: Option<usize>,
}

/// An image placed on a page.
#[derive(Debug, Clone, PartialEq)]
pub struct PdfImage {
    /// x, y, width, height in points; top-left origin, y down.
    pub bbox: [f32; 4],
    pub width_px: u32,
    pub height_px: u32,
}

/// One page of extracted content.
#[derive(Debug, Clone, PartialEq)]
pub struct PdfPage {
    /// 1-based page number.
    pub number: u32,
    pub width: f32,
    pub height: f32,
    /// Body blocks in reading order, followed by furniture (headers, footers, folios).
    pub blocks: Vec<PdfBlock>,
    pub images: Vec<PdfImage>,
    /// No text layer but at least one image: needs OCR (IMP-20).
    pub image_only: bool,
}

/// Import a PDF as a semantic document laid out with `setup` and `styles`.
pub fn import_pdf(
    bytes: &[u8],
    file_name: &str,
    setup: PageSetup,
    styles: StyleSheet,
) -> Result<Imported, ImportError> {
    guarded(|| {
        let pdf = open(bytes)?;
        let a = analyse(&pdf)?;
        Ok(build::build(&pdf, a, file_name, setup, styles))
    })
}

/// Lower level: per-page blocks with geometry and role hints, for the import review
/// panel and the AI semantic pass (IMP-21).
pub fn extract(bytes: &[u8]) -> Result<Vec<PdfPage>, ImportError> {
    guarded(|| {
        let pdf = open(bytes)?;
        let a = analyse(&pdf)?;
        Ok(a.pages.iter().map(|p| p.public(&a.fonts)).collect())
    })
}

/// Run `f`, turning any panic in the parser stack into an error: malformed files
/// must never take the app down.
fn guarded<T>(f: impl FnOnce() -> Result<T, ImportError>) -> Result<T, ImportError> {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(_) => Err(ImportError(
            "the PDF could not be read (malformed file)".into(),
        )),
    }
}

fn open(bytes: &[u8]) -> Result<Pdf, ImportError> {
    if bytes.len() < 8 {
        return Err(ImportError("not a PDF file (too short)".into()));
    }
    let head = &bytes[..bytes.len().min(1024)];
    if !head.windows(5).any(|w| w == b"%PDF-") {
        return Err(ImportError("not a PDF file".into()));
    }
    match Pdf::new(bytes.to_vec()) {
        Ok(p) => Ok(p),
        Err(LoadPdfError::Decryption(e)) => Err(ImportError(format!(
            "the PDF is encrypted and could not be opened without a password ({e:?})"
        ))),
        Err(LoadPdfError::Invalid) => Err(ImportError("the PDF is damaged or invalid".into())),
    }
}

/// A block after analysis.
#[derive(Debug, Clone)]
pub(crate) struct ABlock {
    pub g: GBlock,
    pub kind: BlockKind,
    pub confidence: f32,
    /// Why the rules are unsure (goes to `report.flags`).
    pub doubt: Option<String>,
    pub tag: Option<TagRole>,
    /// Characters of list marker / footnote number to strip from the start.
    pub strip: usize,
    /// List start number (ordered lists).
    pub start: Option<u32>,
    /// Footnote marker text (for matching body superscripts).
    pub note_mark: Option<String>,
    /// First / last text block of its column on the page.
    pub col_first: bool,
    pub col_last: bool,
    pub labelled_by: &'static str,
    /// Cells of a detected table.
    pub table: Option<pm_model::doc::Table>,
}

impl ABlock {
    pub fn new(g: GBlock) -> ABlock {
        ABlock {
            g,
            kind: BlockKind::Body,
            confidence: 0.8,
            doubt: None,
            tag: None,
            strip: 0,
            start: None,
            note_mark: None,
            col_first: false,
            col_last: false,
            labelled_by: "rules",
            table: None,
        }
    }

    pub fn text(&self) -> String {
        self.g
            .lines
            .iter()
            .map(|l| l.text())
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn is_text(&self) -> bool {
        self.g.content == geom::Content::Text
    }
}

pub(crate) struct APage<'a> {
    pub number: u32,
    pub width: f32,
    pub height: f32,
    pub blocks: Vec<ABlock>,
    pub furniture: Vec<(Line, BlockKind)>,
    pub images: Vec<RawImage<'a>>,
    pub image_only: bool,
    pub path_segments: usize,
    pub gutters: Vec<(f32, f32)>,
    /// x0, x1 of the body text.
    pub text_x: (f32, f32),
}

impl APage<'_> {
    fn public(&self, fonts: &[FontInfo]) -> PdfPage {
        let mut blocks: Vec<PdfBlock> = self
            .blocks
            .iter()
            .map(|b| block_public(&b.g, b.kind, fonts))
            .collect();
        for (l, kind) in &self.furniture {
            let g = GBlock {
                lines: vec![l.clone()],
                bb: l.bb,
                content: geom::Content::Text,
                col: l.col,
            };
            blocks.push(block_public(&g, *kind, fonts));
        }
        PdfPage {
            number: self.number,
            width: self.width,
            height: self.height,
            blocks,
            images: self
                .images
                .iter()
                .map(|im| {
                    let (w, h) = im.stream.as_ref().map(images::dimensions).unwrap_or((0, 0));
                    PdfImage {
                        bbox: im.bbox,
                        width_px: w,
                        height_px: h,
                    }
                })
                .collect(),
            image_only: self.image_only,
        }
    }
}

fn block_public(g: &GBlock, kind: BlockKind, fonts: &[FontInfo]) -> PdfBlock {
    let text = g
        .lines
        .iter()
        .map(|l| l.text())
        .collect::<Vec<_>>()
        .join("\n");
    let font = g
        .lines
        .first()
        .map(|l| l.main_font())
        .and_then(|f| fonts.get(f as usize));
    let chars: usize = g.lines.iter().map(|l| l.chars()).sum::<usize>().max(1);
    let bold = g
        .lines
        .iter()
        .map(|l| l.bold_share() * l.chars() as f32)
        .sum::<f32>()
        / chars as f32;
    let italic = g
        .lines
        .iter()
        .map(|l| l.italic_share() * l.chars() as f32)
        .sum::<f32>()
        / chars as f32;
    PdfBlock {
        text,
        bbox: xywh(g.bb),
        font_size: if g.lines.is_empty() { 0.0 } else { g.size() },
        bold: bold > 0.5,
        italic: italic > 0.5,
        font_name: font.map(|f| f.name.clone()).unwrap_or_default(),
        color: g
            .lines
            .first()
            .and_then(|l| l.words.first())
            .map(|w| w.color)
            .unwrap_or([0, 0, 0]),
        lines: g.lines.len(),
        kind: match g.content {
            geom::Content::Text => kind,
            geom::Content::Table => BlockKind::Table,
            geom::Content::Image(_) => BlockKind::Figure,
        },
        column: g.col,
    }
}

pub(crate) fn xywh(bb: [f32; 4]) -> [f32; 4] {
    [bb[0], bb[1], bb[2] - bb[0], bb[3] - bb[1]]
}

pub(crate) struct Analysis<'a> {
    pub pages: Vec<APage<'a>>,
    pub fonts: Vec<FontInfo>,
    pub warnings: Vec<String>,
}

/// Run the extraction and the rules over every page.
fn analyse<'a>(pdf: &'a Pdf) -> Result<Analysis<'a>, ImportError> {
    let pages = pdf.pages();
    if pages.is_empty() {
        return Err(ImportError("the PDF has no pages".into()));
    }
    let mut it = interp::Interp::new();
    let mut warnings = Vec::new();
    // Pass 1: lines per page.
    struct Pre<'a> {
        lines: Vec<Line>,
        content_images: Vec<RawImage<'a>>,
        gutters: Vec<(f32, f32)>,
        width: f32,
        height: f32,
        obj: Option<ObjectIdentifier>,
        path_segments: usize,
        has_text: bool,
        rules: Vec<[f32; 4]>,
    }
    let mut pre: Vec<Pre<'a>> = Vec::with_capacity(pages.len());
    let mut raw = Vec::with_capacity(pages.len());
    let mut fonts = Vec::new();
    for page in pages.iter() {
        let content = it.page(page);
        let (width, height) = page.render_dimensions();
        fonts = content.fonts.clone();
        let clusters = geom::raw_lines(&content, &fonts);
        let prelim = geom::split_lines(clusters.clone(), &[]);
        let gutters = geom::find_gutters(&prelim, height);
        let has_text = prelim.iter().any(|l| {
            l.words
                .iter()
                .any(|w| w.text.chars().any(|c| c.is_alphanumeric()))
        });
        raw.push((clusters, prelim));
        pre.push(Pre {
            lines: Vec::new(),
            content_images: content.images,
            gutters,
            width,
            height,
            obj: page.raw().obj_id(),
            path_segments: content.path_segments,
            has_text,
            rules: content.rules,
        });
    }

    // Pages whose own column analysis failed (a last page with an empty
    // column, a page of short lines) borrow the document's usual gutters when
    // none of their words crosses them.
    let common = geom::common_gutters(
        &pre.iter()
            .map(|p| (p.gutters.as_slice(), p.width))
            .collect::<Vec<_>>(),
    );
    for (p, (clusters, prelim)) in pre.iter_mut().zip(raw) {
        if let Some((g, w)) = &common {
            if p.gutters.len() < g.len()
                && (p.width - w).abs() < 1.0
                && geom::gutters_fit(&prelim, p.height, g)
            {
                p.gutters = g.clone();
            }
        }
        let mut lines = geom::split_lines(clusters, &p.gutters);
        geom::assign_columns(&mut lines, &p.gutters);
        p.lines = lines;
    }

    // Pass 2: running heads/feet and folios across pages (IMP-17).
    let furn = rules::furniture(
        &pre.iter()
            .map(|p| (p.lines.as_slice(), p.height))
            .collect::<Vec<_>>(),
    );

    // Pass 3: blocks and reading order per page.
    let tags = tags::read(pdf);
    let mut out_pages = Vec::with_capacity(pre.len());
    for (i, p) in pre.into_iter().enumerate() {
        let mut body = Vec::new();
        let mut furniture = Vec::new();
        for (j, l) in p.lines.into_iter().enumerate() {
            match furn.get(&(i, j)) {
                Some(kind) => furniture.push((l, *kind)),
                None => body.push(l),
            }
        }
        let text_x = (
            body.iter().map(|l| l.bb[0]).fold(f32::MAX, f32::min),
            body.iter().map(|l| l.bb[2]).fold(f32::MIN, f32::max),
        );
        // Images worth keeping: not stencil masks, not specks or rules.
        let keep: Vec<usize> = p
            .content_images
            .iter()
            .enumerate()
            .filter(|(_, im)| {
                im.bbox[2] >= 12.0
                    && im.bbox[3] >= 12.0
                    && !im.inline
                    && im.stream.as_ref().is_some_and(|s| !images::is_mask(s))
            })
            .map(|(k, _)| k)
            .collect();
        let mut image_boxes: Vec<[f32; 4]> =
            keep.iter().map(|&k| p.content_images[k].bbox).collect();
        // Ruled tables come out of the flow and are ordered like images.
        let body_guess = {
            let mut s: Vec<f32> = body.iter().map(|l| l.size).collect();
            s.sort_by(|a, b| a.total_cmp(b));
            s.get(s.len() / 2).copied().unwrap_or(10.0)
        };
        let (found, body) = tables::detect(body, &p.rules, body_guess);
        let n_images = image_boxes.len();
        for t in &found {
            image_boxes.push([t.bb[0], t.bb[1], t.bb[2] - t.bb[0], t.bb[3] - t.bb[1]]);
        }
        let ordered = geom::blocks_in_order(body, &image_boxes, &p.gutters);
        let mut blocks: Vec<ABlock> = ordered
            .into_iter()
            .map(|mut g| {
                let mut table = None;
                if let geom::Content::Image(k) = g.content {
                    if k >= n_images {
                        let f = &found[k - n_images];
                        table = Some(f.table.clone());
                        g.content = geom::Content::Table;
                        g.col = g.col.or(f.col);
                    } else {
                        g.content = geom::Content::Image(keep[k]);
                    }
                }
                let mut b = ABlock::new(g);
                if table.is_some() {
                    b.kind = BlockKind::Table;
                    b.table = table;
                }
                b
            })
            .collect();
        if let Some(t) = &tags {
            rules::apply_tags(&mut blocks, t, p.obj);
        }
        let big_inline = p
            .content_images
            .iter()
            .any(|im| im.inline && im.bbox[2] > 72.0 && im.bbox[3] > 72.0);
        if big_inline {
            warnings.push(format!("Page {}: inline images are not imported", i + 1));
        }
        let image_only = !p.has_text
            && p.content_images
                .iter()
                .any(|im| im.bbox[2] > 72.0 && im.bbox[3] > 72.0);
        out_pages.push(APage {
            number: i as u32 + 1,
            width: p.width,
            height: p.height,
            blocks,
            furniture,
            images: p.content_images,
            image_only,
            path_segments: p.path_segments,
            gutters: p.gutters,
            text_x,
        });
    }

    // Pass 4: roles (IMP-19).
    let body_size = rules::body_size(&out_pages);
    rules::classify(&mut out_pages, &fonts, body_size);
    let mut a = Analysis {
        pages: out_pages,
        fonts,
        warnings,
    };
    rules::page_warnings(&mut a);
    Ok(a)
}

/// Decode a PDF text string (UTF-16BE with BOM, UTF-8 with BOM, or PDFDocEncoding).
pub(crate) fn pdf_text(b: &[u8]) -> String {
    if b.len() >= 2 && b[0] == 0xFE && b[1] == 0xFF {
        let units: Vec<u16> = b[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes(*c))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if b.len() >= 3 && b[..3] == [0xEF, 0xBB, 0xBF] {
        return String::from_utf8_lossy(&b[3..]).into_owned();
    }
    // PDFDocEncoding matches Latin-1 for printable ranges.
    b.iter().map(|&c| c as char).collect()
}

/// Count of pages each image object appears on (for decorative repeats).
pub(crate) fn image_repeats(pages: &[APage<'_>]) -> HashMap<ObjectIdentifier, usize> {
    let mut m: HashMap<ObjectIdentifier, usize> = HashMap::new();
    for p in pages {
        let mut seen = Vec::new();
        for im in &p.images {
            if let Some(s) = &im.stream {
                let id = s.obj_id();
                if !seen.contains(&id) {
                    seen.push(id);
                    *m.entry(id).or_default() += 1;
                }
            }
        }
    }
    m
}
