//! Ground truth → PDF through the workspace's own layout engine and PDF writer,
//! with folios and running heads (the furniture the importer must remove).

use std::sync::OnceLock;

use pm_layout::{layout, FlowOptions, Fonts, LayoutCache, LayoutResult};
use pm_model::doc::Document;
use pm_pdf::{export_with, PdfOptions};
use pm_text::font::{load_bundled, FontBook};

/// The bundled fonts, loaded once per process and shared between threads
/// (the shaping cache inside [`FontBook`] is thread-safe).
pub fn fonts() -> &'static (FontBook, Fonts) {
    static F: OnceLock<(FontBook, Fonts)> = OnceLock::new();
    F.get_or_init(|| {
        let mut book = FontBook::default();
        let fonts = load_bundled(&mut book).expect("bundled fonts");
        (book, fonts)
    })
}

/// Lay out `doc` with default flow options (folios and running heads on).
pub fn lay_out(doc: &Document) -> LayoutResult {
    let (book, fonts) = fonts();
    layout(
        doc,
        book,
        fonts,
        &mut LayoutCache::default(),
        &FlowOptions::default(),
    )
}

/// A PDF of `doc` plus the furniture lines (folio, running head) of every page.
pub struct PdfOut {
    pub bytes: Vec<u8>,
    pub pages: usize,
    pub furniture: Vec<String>,
}

pub fn emit(doc: &Document) -> PdfOut {
    let (book, _) = fonts();
    let r = lay_out(doc);
    let bytes = export_with(
        &r,
        book,
        &doc.assets,
        &PdfOptions {
            title: doc.meta.title.clone(),
            author: doc.meta.author.clone(),
            language: "en-GB".into(),
            ..PdfOptions::default()
        },
    );
    let furniture = r
        .pages
        .iter()
        .flat_map(|p| p.folio.iter().map(|g| g.shaped.text.clone()))
        .collect();
    PdfOut {
        bytes,
        pages: r.pages.len(),
        furniture,
    }
}
