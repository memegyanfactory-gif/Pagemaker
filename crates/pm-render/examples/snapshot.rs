//! Render the sample document to PNG and PDF for visual checks:
//! `cargo run -p pm-render --release --example snapshot -- <out-dir> [preset] [columns]`
use pm_layout::{layout, FlowOptions, Fonts, LayoutCache};
use pm_model::doc::{Document, StyleSheet};
use pm_model::page::{find_preset, PageSetup};
use pm_model::units::Pt;
use pm_render::{render_page, GlyphCache, Ink};
use pm_text::font::{load_bundled_serif, FontBook};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = std::path::PathBuf::from(args.get(1).cloned().unwrap_or_else(|| "out".into()));
    let preset = args.get(2).cloned().unwrap_or_else(|| "A5".into());
    let columns: u32 = args.get(3).and_then(|c| c.parse().ok()).unwrap_or(1);
    std::fs::create_dir_all(&out).unwrap();
    let src = include_str!("../../../assets/samples/welcome.md");
    let mut book = FontBook::default();
    let fonts = Fonts {
        text: load_bundled_serif(&mut book).unwrap(),
    };
    let mut setup = PageSetup::for_preset(&find_preset(&preset).expect("preset"));
    setup.columns = columns;
    setup.facing_pages = true;
    let doc = Document::from_simple_markdown(setup, StyleSheet::book(Pt(10.5)), src);
    let r = layout(
        &doc,
        &book,
        &fonts,
        &mut LayoutCache::default(),
        &FlowOptions::default(),
    );
    let mut cache = GlyphCache::default();
    for p in r.pages.iter().take(3) {
        let pm = render_page(p, &book, &mut cache, 2.0, Ink::default()).unwrap();
        pm.save_png(out.join(format!("page-{}.png", p.index + 1)))
            .unwrap();
    }
    let pdf = pm_pdf::export(&r, &book, &pm_pdf::PdfOptions::default());
    std::fs::write(out.join("sample.pdf"), pdf).unwrap();
    println!("{} pages, overset {}", r.pages.len(), r.overset_lines);
}
