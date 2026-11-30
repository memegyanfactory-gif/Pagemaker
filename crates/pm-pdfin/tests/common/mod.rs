//! Test PDFs made with the workspace's own layout engine and PDF writer.
#![allow(dead_code)]

use std::collections::BTreeMap;

use pm_layout::{layout, FlowOptions, Fonts, LayoutCache};
use pm_model::doc::{Document, StyleSheet};
use pm_model::page::{find_preset, PageSetup};
use pm_model::units::Pt;
use pm_pdf::{export, PdfOptions};
use pm_text::font::{load_bundled, FontBook};

pub const WELCOME: &str = include_str!("../../../../assets/samples/welcome.md");

pub fn setup(preset: &str, columns: u32) -> PageSetup {
    let mut s = PageSetup::for_preset(&find_preset(preset).expect("preset"));
    s.columns = columns;
    s
}

pub fn styles(size: f64) -> StyleSheet {
    StyleSheet::book(Pt(size))
}

/// Lay out `doc` and export it; returns the PDF bytes and the page count.
pub fn pdf_of(doc: &Document, title: &str) -> (Vec<u8>, usize) {
    let mut book = FontBook::default();
    let fonts: Fonts = load_bundled(&mut book).expect("bundled fonts");
    let r = layout(
        doc,
        &book,
        &fonts,
        &mut LayoutCache::default(),
        &FlowOptions::default(),
    );
    let bytes = export(
        &r,
        &book,
        &PdfOptions {
            title: title.into(),
            include_bleed: true,
            ..PdfOptions::default()
        },
    );
    (bytes, r.pages.len())
}

pub fn markdown_pdf(md: &str, preset: &str, columns: u32, size: f64) -> (Vec<u8>, usize, Document) {
    let doc = Document::from_simple_markdown(setup(preset, columns), styles(size), md);
    let (b, n) = pdf_of(&doc, "Untitled");
    (b, n, doc)
}

/// Multiset of words in a document's body and notes.
pub fn words(doc: &Document) -> BTreeMap<String, usize> {
    let mut m = BTreeMap::new();
    for b in doc
        .stories
        .iter()
        .flat_map(|s| s.blocks.iter())
        .chain(doc.notes.iter().flat_map(|n| n.blocks.iter()))
    {
        for w in b.text().split_whitespace() {
            *m.entry(w.to_string()).or_insert(0) += 1;
        }
    }
    m
}

/// Words present in `a` but missing (or fewer) in `b`, and vice versa.
pub fn word_diff(
    a: &BTreeMap<String, usize>,
    b: &BTreeMap<String, usize>,
) -> (Vec<String>, Vec<String>) {
    let mut missing = Vec::new();
    let mut extra = Vec::new();
    for (w, &n) in a {
        let m = b.get(w).copied().unwrap_or(0);
        if m < n {
            missing.push(format!("{w} x{}", n - m));
        }
    }
    for (w, &n) in b {
        let m = a.get(w).copied().unwrap_or(0);
        if m < n {
            extra.push(format!("{w} x{}", n - m));
        }
    }
    (missing, extra)
}

/// Dump blocks for debugging (`cargo test -- --nocapture`).
pub fn dump(doc: &Document) {
    for b in doc.stories.iter().flat_map(|s| s.blocks.iter()) {
        let t = b.text();
        let short: String = t.chars().take(90).collect();
        eprintln!(
            "{:<22} p{:?} {}",
            b.role.label(),
            b.prov.as_ref().and_then(|p| p.page),
            short
        );
    }
}
