//! Layout timing: `cargo run -p pm-layout --release --example bench`.
use std::time::Instant;

use pm_layout::{layout, FlowOptions, Fonts, LayoutCache};
use pm_model::doc::{Document, StyleSheet};
use pm_model::page::{find_preset, PageSetup};
use pm_model::units::Pt;
use pm_text::font::{load_bundled_serif, FontBook};

fn main() {
    let mut src = String::new();
    for c in 1..=40 {
        src.push_str(&format!("# Chapter {c}\n\n"));
        for p in 0..25 {
            src.push_str(&format!(
                "Paragraph {p}. A page layout program places text and pictures on pages the way a \
                 paste-up artist once did on a drafting table. Text flows from frame to frame, and \
                 when the page size changes, every paragraph is composed again so that spacing stays \
                 even. Hyphenation and justification work together to avoid rivers of white space.\n\n"
            ));
        }
    }
    let mut book = FontBook::default();
    let fonts = Fonts {
        text: load_bundled_serif(&mut book).unwrap(),
    };
    let mut doc = Document::from_simple_markdown(
        PageSetup::for_preset(&find_preset("6 × 9 in").unwrap()),
        StyleSheet::book(Pt(10.5)),
        &src,
    );
    let mut cache = LayoutCache::default();
    let t = Instant::now();
    let r = layout(&doc, &book, &fonts, &mut cache, &FlowOptions::default());
    println!("cold 6x9:  {} pages in {:?}", r.pages.len(), t.elapsed());
    let t = Instant::now();
    let r = layout(&doc, &book, &fonts, &mut cache, &FlowOptions::default());
    println!("warm 6x9:  {} pages in {:?}", r.pages.len(), t.elapsed());
    doc.setup = PageSetup::for_preset(&find_preset("A5").unwrap());
    let t = Instant::now();
    let r = layout(&doc, &book, &fonts, &mut cache, &FlowOptions::default());
    println!(
        "resize A5: {} pages in {:?} (shaping cache warm)",
        r.pages.len(),
        t.elapsed()
    );
}
