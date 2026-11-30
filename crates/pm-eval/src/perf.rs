//! Performance budgets (TEST-07): long generated books, timed.

use std::time::{Duration, Instant};

use pm_layout::{layout, FlowOptions, LayoutCache};
use pm_model::doc::Document;
use pm_model::page::{find_preset, PageSetup};
use pm_model::templates;
use pm_text::font::{load_bundled, FontBook};

use crate::corpus::import_setup;
use crate::emit::docx;
use crate::truth::{generate, Features, Spec};

/// A long book with every kind of block, set with the Book template at `preset`.
pub fn book(chapters: usize, preset: &str) -> Document {
    let base = PageSetup::for_preset(&find_preset(preset).expect("preset"));
    let (setup, styles) = templates::apply("Book", &base);
    let mut spec = Spec::new(77, Features::all());
    spec.chapters = chapters;
    spec.sections = (3, 4);
    spec.paragraphs = (3, 5);
    generate(&spec, setup, styles)
}

/// Chapters that give at least 100 and 300 pages of 6 × 9 in.
pub const CHAPTERS_100: usize = 11;
pub const CHAPTERS_300: usize = 36;

#[derive(Debug, Clone)]
pub struct Timings {
    pub pages: usize,
    /// First layout: fresh shaping cache and paragraph cache (fonts loaded).
    pub cold: Duration,
    /// Same size again, caches warm (e.g. after an edit elsewhere).
    pub warm: Duration,
    /// Page size changed (6 × 9 in → A5): every paragraph re-composed, shaping warm.
    pub resize: Duration,
    pub resize_pages: usize,
}

fn with_size(doc: &Document, preset: &str) -> Document {
    let base = PageSetup::for_preset(&find_preset(preset).expect("preset"));
    let (setup, styles) = templates::apply("Book", &base);
    let mut d = doc.clone();
    d.setup = setup;
    d.styles = styles;
    d
}

/// Time cold layout, warm re-layout and a re-flow to another page size.
pub fn time_layout(doc: &Document) -> Timings {
    let mut book = FontBook::default();
    let fonts = load_bundled(&mut book).expect("fonts");
    let mut cache = LayoutCache::default();
    let opts = FlowOptions::default();
    let t = Instant::now();
    let r = layout(doc, &book, &fonts, &mut cache, &opts);
    let cold = t.elapsed();
    let t = Instant::now();
    let _ = layout(doc, &book, &fonts, &mut cache, &opts);
    let warm = t.elapsed();
    let a5 = with_size(doc, "A5");
    let t = Instant::now();
    let r2 = layout(&a5, &book, &fonts, &mut cache, &opts);
    let resize = t.elapsed();
    Timings {
        pages: r.pages.len(),
        cold,
        warm,
        resize,
        resize_pages: r2.pages.len(),
    }
}

/// Time "open": import a DOCX of the book and lay it out (fresh caches).
pub fn time_open_docx(doc: &Document) -> (Duration, Duration, usize) {
    let bytes = docx::emit(doc, docx::Flavour::Clean);
    let (setup, styles) = import_setup();
    let t = Instant::now();
    let imp = pm_import::import(&bytes, "book.docx", setup, styles).expect("import");
    let import = t.elapsed();
    let d = with_size(&imp.doc, "6 × 9 in");
    let mut book = FontBook::default();
    let fonts = load_bundled(&mut book).expect("fonts");
    let t = Instant::now();
    let r = layout(
        &d,
        &book,
        &fonts,
        &mut LayoutCache::default(),
        &FlowOptions::default(),
    );
    (import, t.elapsed(), r.pages.len())
}
