use super::*;
use pm_layout::{layout, FlowOptions, LayoutCache};
use pm_model::doc::{Document, StyleSheet};
use pm_model::page::{find_preset, PageSetup};
use pm_model::units::Pt;
use pm_text::font::load_bundled;

fn make(preset: &str) -> (Vec<u8>, usize) {
    let mut book = FontBook::default();
    let fonts = load_bundled(&mut book).unwrap();
    let src = "# Hello\n\nThe quick brown fox jumps over the lazy dog. AV Wa To.\n\n".repeat(30);
    let doc = Document::from_simple_markdown(
        PageSetup::for_preset(&find_preset(preset).unwrap()),
        StyleSheet::book(Pt(11.0)),
        &src,
    );
    let mut cache = LayoutCache::default();
    let r = layout(&doc, &book, &fonts, &mut cache, &FlowOptions::default());
    (export(&r, &book, &PdfOptions::default()), r.pages.len())
}

#[test]
fn writes_a_well_formed_pdf() {
    let (bytes, pages) = make("A5");
    assert!(bytes.starts_with(b"%PDF-"));
    assert!(bytes.ends_with(b"%%EOF") || bytes.ends_with(b"%%EOF\n"));
    let s = String::from_utf8_lossy(&bytes);
    assert_eq!(
        s.matches("/Type /Page\n").count() + s.matches("/Type /Page ").count(),
        pages.max(1).min(pages)
    );
    assert!(s.contains("/FontFile2"));
    assert!(s.contains("/ToUnicode"));
}

#[test]
fn page_boxes_are_exact() {
    // 6 × 9 in with 0.125 in bleed: trim 432 × 648 pt, media 450 × 666 pt.
    let (bytes, _) = make("6 × 9 in");
    let s = String::from_utf8_lossy(&bytes);
    assert!(
        s.contains("/TrimBox [9 9 441 657]"),
        "{}",
        &s[..s.len().min(2000)]
    );
    assert!(s.contains("/MediaBox [0 0 450 666]"));
}

/// TEST-05: the exported PDF, rasterised by an independent PDF renderer
/// (hayro), matches our own screen renderer pixel for pixel (within AA noise).
#[test]
fn pdf_matches_screen_render() {
    use hayro::hayro_interpret::InterpreterSettings;
    use hayro::hayro_syntax::Pdf as HPdf;
    use hayro::vello_cpu::color::palette::css::WHITE;
    use hayro::{render, PixmapSettings, RenderCache, RenderSettings};

    let mut book = FontBook::default();
    let fonts = load_bundled(&mut book).unwrap();
    let src = include_str!("../../../assets/samples/welcome.md");
    let doc = Document::from_simple_markdown(
        // Letter is a whole number of points, so both rasterisers agree on the
        // pixel grid exactly (A5 would differ by a sub-pixel rounding shift).
        PageSetup::for_preset(&find_preset("Letter").unwrap()),
        StyleSheet::book(Pt(10.5)),
        src,
    );
    let r = layout(
        &doc,
        &book,
        &fonts,
        &mut LayoutCache::default(),
        &FlowOptions::default(),
    );
    let bytes = export(
        &r,
        &book,
        &PdfOptions {
            title: "t".into(),
            include_bleed: false,
            ..PdfOptions::default()
        },
    );

    let pdf = HPdf::new(bytes).expect("hayro parses our PDF");
    let pages = pdf.pages();
    assert_eq!(pages.len(), r.pages.len());
    let scale = 2.0f32;
    let cache = RenderCache::new();
    let theirs = render(
        &pages[0],
        &cache,
        &InterpreterSettings::default(),
        &RenderSettings::default(),
        &PixmapSettings {
            x_scale: scale,
            y_scale: scale,
            bg_color: WHITE,
        },
    );
    let ours = pm_render::render_page(
        &r.pages[0],
        &book,
        &mut pm_render::GlyphCache::default(),
        scale,
        pm_render::Ink([0, 0, 0, 255]),
    )
    .unwrap();
    // Sizes may differ by one pixel from rounding (595.28 pt × 2 = 1190.55 px).
    let (wa, ha) = (theirs.width() as usize, theirs.height() as usize);
    let (wb, hb) = (ours.width() as usize, ours.height() as usize);
    assert!(
        wa.abs_diff(wb) <= 1 && ha.abs_diff(hb) <= 1,
        "{wa}x{ha} vs {wb}x{hb}"
    );

    if let Ok(dir) = std::env::var("PM_DUMP") {
        let _ = std::fs::write(format!("{dir}/pdf.png"), theirs.clone().into_png().unwrap());
        let _ = ours.save_png(format!("{dir}/screen.png"));
    }
    let a = theirs.data_as_u8_slice();
    let b = ours.data();
    // Two different anti-aliasing rasterisers never agree pixel for pixel, so
    // compare 4×4 block averages: a misplaced glyph or a wrong font still shows
    // up, edge-coverage noise does not.
    let (w, h) = (wa.min(wb), ha.min(hb));
    let block = |buf: &[u8], stride: usize, bx: usize, by: usize| -> i32 {
        let mut sum = 0i32;
        for y in by * 4..by * 4 + 4 {
            for x in bx * 4..bx * 4 + 4 {
                sum += buf[(y * stride + x) * 4] as i32;
            }
        }
        sum / 16
    };
    let mut ink_a = 0usize;
    let mut differ = 0usize;
    for by in 0..h / 4 {
        for bx in 0..w / 4 {
            let ga = block(a, wa, bx, by);
            let gb = block(b, wb, bx, by);
            if ga < 230 {
                ink_a += 1;
            }
            if (ga - gb).abs() > 48 {
                differ += 1;
            }
        }
    }
    assert!(
        ink_a > 2_000,
        "PDF render shows text ({ink_a} inked blocks)"
    );
    let ratio = differ as f64 / ink_a as f64;
    eprintln!(
        "screen vs PDF: {differ} of {ink_a} inked blocks differ ({:.3}%)",
        ratio * 100.0
    );
    assert!(
        ratio < 0.02,
        "screen and PDF differ on {:.2}% of inked blocks",
        ratio * 100.0
    );
}
