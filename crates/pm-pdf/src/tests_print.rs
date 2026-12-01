//! Tests for subsetting, colour, PDF/X-4, printer's marks and tagging.

use super::*;
use hayro::hayro_interpret::font::GlyphRun as HGlyphRun;
use hayro::hayro_interpret::hayro_cmap::BfString;
use hayro::hayro_interpret::hayro_syntax::object::Dict as HDict;
use hayro::hayro_interpret::kurbo::{Affine, BezPath, Rect as KRect};
use hayro::hayro_interpret::{
    interpret_page, BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image,
    ImageDrawProps, InterpreterCache, InterpreterSettings, SoftMask,
};
use hayro::hayro_syntax::Pdf as HPdf;
use pm_layout::{layout, FlowOptions, LayoutCache};
use pm_model::doc::{Block, BlockId, Document, Figure, Role, Run, StyleSheet};
use pm_model::page::{find_preset, PageSetup};
use pm_model::units::Pt;
use pm_text::font::load_bundled;

const WELCOME: &str = include_str!("../../../assets/samples/welcome.md");
/// 2026-11-30, fixed for reproducible output.
const TS: i64 = 1_796_000_000;

/// Collects the text (via ToUnicode) and marked-content tags hayro sees.
#[derive(Default)]
struct TextDevice {
    text: String,
    missing: usize,
    images: usize,
    tags: Vec<String>,
}

impl<'a> Device<'a> for TextDevice {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(&mut self, _: f32, _: Option<SoftMask<'a>>, _: BlendMode) {}
    fn draw_glyph_run(&mut self, run: &HGlyphRun<'_, 'a>, _: DrawProps<'a>, _: &DrawMode) {
        for g in run.glyphs() {
            match g.as_unicode() {
                Some(BfString::Char(c)) => self.text.push(c),
                Some(BfString::String(s)) => self.text.push_str(&s),
                None => self.missing += 1,
            }
        }
        self.text.push(' ');
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {
        self.images += 1;
    }
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
    fn begin_marked_content(&mut self, tag: &[u8], _: Option<&HDict<'_>>) {
        self.tags.push(String::from_utf8_lossy(tag).into_owned());
    }
}

fn extract(bytes: Vec<u8>) -> Vec<TextDevice> {
    let pdf = HPdf::new(bytes).expect("hayro parses our PDF");
    let cache = InterpreterCache::new();
    pdf.pages()
        .iter()
        .map(|page| {
            let mut ctx = Context::new(
                Affine::IDENTITY,
                KRect::new(0.0, 0.0, 2000.0, 2000.0),
                &cache,
                page.xref(),
                InterpreterSettings::default(),
            );
            let mut dev = TextDevice::default();
            interpret_page(page, &mut ctx, &mut dev);
            dev
        })
        .collect()
}

/// Decoded content stream of each page.
fn contents(bytes: &[u8]) -> Vec<String> {
    let pdf = HPdf::new(bytes.to_vec()).unwrap();
    pdf.pages()
        .iter()
        .map(|p| String::from_utf8_lossy(p.page_stream().unwrap_or(&[])).into_owned())
        .collect()
}

fn welcome(preset: &str) -> (LayoutResult, FontBook) {
    let mut book = FontBook::default();
    let fonts = load_bundled(&mut book).unwrap();
    let doc = Document::from_simple_markdown(
        PageSetup::for_preset(&find_preset(preset).unwrap()),
        StyleSheet::book(Pt(10.5)),
        WELCOME,
    );
    let r = layout(
        &doc,
        &book,
        &fonts,
        &mut LayoutCache::default(),
        &FlowOptions::default(),
    );
    (r, book)
}

#[test]
fn subset_fonts_shrink_the_file_and_keep_the_text() {
    let (r, book) = welcome("Letter");
    let whole = export(
        &r,
        &book,
        &PdfOptions {
            subset_fonts: false,
            ..PdfOptions::default()
        },
    );
    let sub = export(&r, &book, &PdfOptions::default());
    eprintln!(
        "welcome.md, {} pages: whole fonts {} bytes, subset {} bytes ({:.1}%)",
        r.pages.len(),
        whole.len(),
        sub.len(),
        sub.len() as f64 * 100.0 / whole.len() as f64
    );
    assert!(
        sub.len() * 2 < whole.len(),
        "{} vs {}",
        sub.len(),
        whole.len()
    );
    let s = String::from_utf8_lossy(&sub);
    // Subset names carry a tag: six capital letters and a plus sign.
    let tagged = s
        .match_indices("/BaseFont /")
        .filter(|(i, _)| {
            let n = s[i + 11..].as_bytes();
            n.len() > 7 && n[..6].iter().all(|b| b.is_ascii_uppercase()) && n[6] == b'+'
        })
        .count();
    assert!(tagged >= 2, "subset font names carry a tag");

    let a = extract(whole);
    let b = extract(sub);
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x.text, y.text, "subsetting changes no extracted text");
        assert_eq!(y.missing, 0, "every glyph maps to Unicode");
    }
    // hayro reports one run per TJ string; join them to compare words.
    let all: String = b.iter().map(|d| d.text.replace(' ', "")).collect();
    for w in ["Galleys", "typesetter", "scalpel", "Chapter", "justified"] {
        assert!(all.contains(w), "{w} extractable: {}", &all[..600]);
    }
}

#[test]
fn cmyk_output_uses_device_cmyk_and_k_only_black() {
    let (r, book) = welcome("A5");
    let bytes = export(
        &r,
        &book,
        &PdfOptions {
            color: PdfColor::Cmyk,
            ..PdfOptions::default()
        },
    );
    let pages = contents(&bytes);
    let c = &pages[0];
    assert!(!c.contains(" rg"), "no RGB fills left");
    let fills: Vec<&str> = c.lines().filter(|l| l.ends_with(" k")).collect();
    assert!(!fills.is_empty(), "DeviceCMYK fill operators");
    // Near-black body text goes on the black plate only.
    let k_only = fills.iter().any(|l| {
        let v: Vec<f32> = l
            .split_whitespace()
            .take(4)
            .filter_map(|n| n.parse().ok())
            .collect();
        v.len() == 4 && v[..3] == [0.0, 0.0, 0.0] && v[3] >= 0.85
    });
    assert!(k_only, "{fills:?}");
    // Still renders and extracts.
    let t = extract(bytes);
    assert!(t[0].text.contains("Art"));
}

fn png(w: u32, h: u32, alpha: bool) -> Vec<u8> {
    let mut img = image::RgbaImage::new(w, h);
    for (x, y, p) in img.enumerate_pixels_mut() {
        *p = image::Rgba([
            (x * 255 / (w - 1)) as u8,
            40,
            (y * 255 / (h - 1)) as u8,
            if alpha && x < 2 { 128 } else { 255 },
        ]);
    }
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// A short document with a heading, a list, a paragraph and a figure.
fn figure_doc(alpha: bool) -> (Document, LayoutResult, FontBook) {
    let mut book = FontBook::default();
    let fonts = load_bundled(&mut book).unwrap();
    let mut d = Document::from_simple_markdown(
        PageSetup::for_preset(&find_preset("6 × 9 in").unwrap()),
        StyleSheet::book(Pt(11.0)),
        "# Title\n\nA paragraph of body text.\n\n- first item\n- second item\n\nAfter the list.\n",
    );
    let a = d.add_asset("p.png", "image/png", png(16, 12, alpha), 16, 12);
    let s = d.stories[0].id;
    let mut b = Block::new(
        BlockId(0),
        Role::Figure,
        vec![Run::plain("Figure 1. Gradient.")],
    );
    b.figure = Some(Figure {
        asset: a,
        alt: "A red-blue gradient".into(),
        width: 0.5,
    });
    d.push(s, b);
    d.assign_ids();
    let r = layout(
        &d,
        &book,
        &fonts,
        &mut LayoutCache::default(),
        &FlowOptions::default(),
    );
    (d, r, book)
}

#[test]
fn pdf_x4_has_the_required_structure() {
    let (d, r, book) = figure_doc(true);
    let bytes = export_document(
        &d,
        &r,
        &book,
        &PdfOptions {
            title: "X4 test".into(),
            standard: PdfStandard::X4,
            timestamp: Some(TS),
            ..PdfOptions::default().with_printer_marks(true)
        },
    );
    let s = String::from_utf8_lossy(&bytes);
    assert!(s.starts_with("%PDF-1.6"), "PDF/X-4 is based on PDF 1.6");
    for key in [
        "/GTS_PDFXVersion (PDF/X-4)",
        "/Trapped /False",
        "/OutputIntents [",
        "/S /GTS_PDFX",
        "/OutputConditionIdentifier (PM Generic CMYK)",
        "/DestOutputProfile",
        "/N 4",
        "/TrimBox [",
        "/BleedBox [",
        "/Metadata",
        "/ID [",
        "/CreationDate (D:20261130",
        "/ModDate (D:20261130",
        "/Title (X4 test)",
        "/FontFile2",
        "/Type /Metadata",
    ] {
        assert!(s.contains(key), "missing {key}");
    }
    for bad in ["/Encrypt", "/DeviceRGB", "/Annots", "/Subtype /Link"] {
        assert!(!s.contains(bad), "{bad} not allowed here");
    }
    // XMP: identification and dates agree with the Info dictionary.
    for key in [
        "pdfxid:GTS_PDFXVersion>PDF/X-4<",
        "pdf:Trapped>False<",
        "xmpMM:DocumentID>uuid:",
        "xmpMM:RenditionClass>default<",
        "xmp:CreateDate>2026-11-30T",
    ] {
        assert!(s.contains(key), "XMP lacks {key}");
    }
    // Every font is embedded: one font program per descendant font.
    assert_eq!(
        s.matches("/Subtype /CIDFontType2").count(),
        s.matches("/FontFile2").count()
    );
    // Each page's trim box lies inside its bleed box, inside the media box.
    let pdf = HPdf::new(bytes.clone()).unwrap();
    for p in pdf.pages().iter() {
        let get = |k: &str| -> Vec<f32> {
            let a: hayro::hayro_syntax::object::Array<'_> = p.raw().get(k).unwrap();
            a.iter::<f32>().collect()
        };
        let (m, b, t) = (get("MediaBox"), get("BleedBox"), get("TrimBox"));
        assert!(m[0] <= b[0] && b[0] <= t[0] && t[2] <= b[2] && b[2] <= m[2]);
        assert!(m[1] <= b[1] && b[1] <= t[1] && t[3] <= b[3] && b[3] <= m[3]);
    }
    assert!(moxcms::ColorProfile::new_from_slice(generic_cmyk_icc()).is_ok());
}

#[test]
fn cmyk_images_are_converted() {
    let (d, r, book) = figure_doc(true);
    let bytes = export_document(
        &d,
        &r,
        &book,
        &PdfOptions {
            color: PdfColor::Cmyk,
            ..PdfOptions::default()
        },
    );
    let s = String::from_utf8_lossy(&bytes);
    assert!(s.contains("/ColorSpace /DeviceCMYK"));
    assert!(!s.contains("/DeviceRGB"));
    assert!(s.contains("/SMask"));
    assert!(
        s.contains("/Group <<"),
        "transparency group for the soft mask"
    );
    let pdf = HPdf::new(bytes.clone()).unwrap();
    let img = pdf
        .objects()
        .into_iter()
        .filter_map(|o| match o {
            hayro::hayro_syntax::object::Object::Stream(st) => Some(st),
            _ => None,
        })
        .find(|st| {
            st.dict()
                .get::<hayro::hayro_syntax::object::Name<'_>>("ColorSpace")
                .is_some_and(|n| n.as_ref() == b"DeviceCMYK")
        })
        .expect("a CMYK image");
    let data = img.decoded().unwrap();
    assert_eq!(data.len(), 16 * 12 * 4, "four bytes per pixel");
    // Pixel (15, 0) is red with a little green: magenta and yellow ink.
    let px = &data[15 * 4..16 * 4];
    assert!(px[1] > 150 && px[2] > 100 && px[0] < 60, "{px:?}");
    assert_eq!(extract(bytes)[0].images, 1);
}

#[test]
fn printer_marks_sit_in_the_slug() {
    let (r, book) = welcome("6 × 9 in");
    let bytes = export(
        &r,
        &book,
        &PdfOptions {
            title: "Book".into(),
            file_name: "book.pmd2".into(),
            timestamp: Some(TS),
            ..PdfOptions::default().with_printer_marks(true)
        },
    );
    let s = String::from_utf8_lossy(&bytes);
    // Trim 432 × 648, bleed 9, slug 18: media 486 × 702, trim at (27, 27).
    assert!(s.contains("/MediaBox [0 0 486 702]"));
    assert!(s.contains("/TrimBox [27 27 459 675]"));
    assert!(s.contains("/BleedBox [18 18 468 684]"));
    assert!(s.contains("/Separation /All /DeviceCMYK"));
    let c = &contents(&bytes)[1];
    assert!(c.contains("/All CS") && c.contains("/All cs"));
    // Four registration targets of four curves each.
    assert!(c.lines().filter(|l| l.ends_with(" c")).count() >= 16);
    let t = extract(bytes);
    assert!(t[1].text.contains("book.pmd2"), "{}", t[1].text);
    assert!(t[1].text.contains("Page 2"));
    assert!(t[1].text.contains("2026-11-30"));
}

#[test]
fn tagged_pdf_has_a_structure_tree() {
    let (d, r, book) = figure_doc(false);
    let bytes = export_document(
        &d,
        &r,
        &book,
        &PdfOptions {
            tagged: true,
            language: "en-GB".into(),
            ..PdfOptions::default()
        },
    );
    let s = String::from_utf8_lossy(&bytes);
    for key in [
        "/StructTreeRoot",
        "/Marked true",
        "/ParentTree",
        "/StructParents 0",
        "/S /Document",
        "/S /H1",
        "/S /P",
        "/S /L",
        "/S /LI",
        "/S /LBody",
        "/S /Figure",
        "/S /Caption",
        "/Alt (A red-blue gradient)",
        "/Lang (en-GB)",
    ] {
        assert!(s.contains(key), "missing {key}");
    }
    let t = extract(bytes);
    let tags = &t[0].tags;
    assert!(tags.iter().any(|t| t == "H1"), "{tags:?}");
    assert!(tags.iter().any(|t| t == "Figure"));
    assert!(tags.iter().any(|t| t == "LBody"));
    assert!(tags.iter().any(|t| t == "Artifact"), "folio is an artifact");
}

fn lrect(x: f64, y: f64, w: f64, h: f64) -> pm_layout::Rect {
    pm_layout::Rect { x, y, w, h }
}

/// `figure_doc` with a rounded rectangle, an ellipse and a line on page 1, and
/// the figure's image cropped to its left half.
fn shapes_doc() -> (Document, LayoutResult, FontBook) {
    use pm_layout::{ShapeBox, ShapeKind};
    let (d, mut r, book) = figure_doc(false);
    let p = &mut r.pages[0];
    p.shapes.push(ShapeBox {
        kind: ShapeKind::Rect { radius: 6.0 },
        rect: lrect(40.0, 40.0, 100.0, 50.0),
        fill: Some([200, 30, 30]),
        stroke: Some(([0, 0, 0], 1.5)),
    });
    p.shapes.push(ShapeBox {
        kind: ShapeKind::Ellipse,
        rect: lrect(160.0, 40.0, 60.0, 40.0),
        fill: Some([30, 30, 200]),
        stroke: None,
    });
    p.shapes.push(ShapeBox {
        kind: ShapeKind::Line { rising: true },
        rect: lrect(40.0, 100.0, 100.0, 20.0),
        fill: Some([1, 2, 3]),
        stroke: Some(([0, 120, 0], 2.0)),
    });
    let im = r
        .pages
        .iter_mut()
        .flat_map(|p| p.images.iter_mut())
        .next()
        .expect("figure image");
    im.clip = lrect(im.rect.x, im.rect.y, im.rect.w / 2.0, im.rect.h);
    (d, r, book)
}

#[test]
fn shapes_and_clipped_images_are_drawn() {
    let (d, r, book) = shapes_doc();
    let img_page = r.pages.iter().position(|p| !p.images.is_empty()).unwrap();
    let ph = r.pages[img_page].height;
    let im = r.pages[img_page].images[0];
    let bytes = export_document(&d, &r, &book, &PdfOptions::default());
    let pages = contents(&bytes);
    let c = &pages[0];
    let lines: Vec<&str> = c.lines().collect();
    // Rounded rect: four corner curves; ellipse: four more.
    assert!(lines.iter().filter(|l| l.ends_with(" c")).count() >= 8);
    assert!(lines.contains(&"B"), "rounded rect filled and stroked: {c}");
    assert!(lines.contains(&"f"), "ellipse filled");
    assert!(lines.contains(&"S"), "line stroked");
    assert!(lines.contains(&"1.5 w") && lines.contains(&"2 w"));
    assert!(lines.iter().any(|l| l.ends_with(" RG")), "stroke colour");
    // Shapes come before the text.
    let first_shape = c.find(" c\n").unwrap();
    let first_text = c.find("BT").unwrap();
    assert!(first_shape < first_text);
    // The cropped image: clip path with the clip rectangle, inside q/Q.
    let c = &pages[img_page];
    let clip = format!(
        "{} {} {} {} re\nW\nn",
        im.clip.x as f32,
        (ph - im.clip.y - im.clip.h) as f32,
        im.clip.w as f32,
        im.clip.h as f32
    );
    let at = c.find(&clip).unwrap_or_else(|| panic!("{clip} in {c}"));
    let q = c[..at].rfind("q\n").unwrap();
    let do_ = c[at..].find(" Do").unwrap() + at;
    let end = c[do_..].find('Q').unwrap() + do_;
    assert!(q < at && at < do_ && do_ < end);
    // Still a valid file that draws the image.
    let t = extract(bytes);
    assert_eq!(t.iter().map(|p| p.images).sum::<usize>(), 1);
}

#[test]
fn shapes_follow_cmyk_and_tagging() {
    let (d, r, book) = shapes_doc();
    let bytes = export_document(
        &d,
        &r,
        &book,
        &PdfOptions {
            color: PdfColor::Cmyk,
            tagged: true,
            ..PdfOptions::default()
        },
    );
    let c = &contents(&bytes)[0];
    assert!(!c.contains(" rg") && !c.contains(" RG"), "no RGB left: {c}");
    assert!(c.lines().any(|l| l.ends_with(" K")), "CMYK stroke");
    // The shapes sit in an Artifact before the first text.
    let art = c.find("/Artifact").unwrap();
    assert!(art < c.find(" c\n").unwrap());
    assert!(c.find(" c\n").unwrap() < c.find("BT").unwrap());
}

#[test]
fn export_is_reproducible() {
    let (d, r, book) = figure_doc(true);
    let a = export_document(&d, &r, &book, &PdfOptions::default());
    let b = export_document(&d, &r, &book, &PdfOptions::default());
    assert!(a == b);
    assert!(!String::from_utf8_lossy(&a).contains("/CreationDate"));
    let x4 = PdfOptions {
        standard: PdfStandard::X4,
        timestamp: Some(TS),
        ..PdfOptions::default().with_printer_marks(true)
    };
    let a = export_document(&d, &r, &book, &x4);
    let b = export_document(&d, &r, &book, &x4);
    assert!(a == b, "PDF/X with a fixed date is reproducible");
}
