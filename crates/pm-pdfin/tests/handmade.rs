//! Edge cases written by hand with `pdf-writer`: standard 14 fonts without a
//! ToUnicode map, rotated text, running heads, code, footnotes, images (JPEG
//! pass-through and Flate → PNG), image-only pages, tagged structure, and
//! malformed input.

use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str, TextStr};
use pm_model::doc::StyleSheet;
use pm_model::doc::{NoteKind, Role};
use pm_model::page::{find_preset, PageSetup};
use pm_model::units::Pt;
use pm_pdfin::{extract, import_pdf, BlockKind};

const W: f32 = 612.0;
const H: f32 = 792.0;

/// Fonts available on every page: F1 Helvetica, F2 Helvetica-Bold, F3 Courier,
/// F4 Times-Roman, F5 Times-Italic (all WinAnsi, no ToUnicode).
struct Builder {
    pdf: Pdf,
    next: i32,
    tree: Ref,
    catalog: Ref,
    fonts: Vec<(&'static [u8], Ref)>,
    pages: Vec<Ref>,
    struct_root: Option<Ref>,
}

impl Builder {
    fn new() -> Builder {
        let mut b = Builder {
            pdf: Pdf::new(),
            next: 0,
            tree: Ref::new(1),
            catalog: Ref::new(2),
            fonts: Vec::new(),
            pages: Vec::new(),
            struct_root: None,
        };
        b.next = 2;
        for (name, base) in [
            (&b"F1"[..], &b"Helvetica"[..]),
            (b"F2", b"Helvetica-Bold"),
            (b"F3", b"Courier"),
            (b"F4", b"Times-Roman"),
            (b"F5", b"Times-Italic"),
        ] {
            let id = b.id();
            b.pdf
                .type1_font(id)
                .base_font(Name(base))
                .encoding_predefined(Name(b"WinAnsiEncoding"));
            b.fonts.push((name, id));
        }
        b
    }

    fn id(&mut self) -> Ref {
        self.next += 1;
        Ref::new(self.next)
    }

    /// Add a page; `images` are (resource name, image ref).
    fn page(&mut self, content: Content, images: &[(&[u8], Ref)]) -> Ref {
        let page = self.id();
        let cid = self.id();
        let mut p = self.pdf.page(page);
        p.parent(self.tree)
            .media_box(Rect::new(0.0, 0.0, W, H))
            .contents(cid);
        if self.struct_root.is_some() {
            p.pair(Name(b"StructParents"), self.pages.len() as i32);
        }
        let mut res = p.resources();
        let mut f = res.fonts();
        for (n, r) in &self.fonts {
            f.pair(Name(n), *r);
        }
        f.finish();
        let mut x = res.x_objects();
        for (n, r) in images {
            x.pair(Name(n), *r);
        }
        x.finish();
        res.finish();
        p.finish();
        self.pdf.stream(cid, &content.finish());
        self.pages.push(page);
        page
    }

    fn finish(mut self, title: Option<&str>) -> Vec<u8> {
        let mut cat = self.pdf.catalog(self.catalog);
        cat.pages(self.tree);
        if let Some(r) = self.struct_root {
            cat.pair(Name(b"StructTreeRoot"), r);
            cat.insert(Name(b"MarkInfo"))
                .dict()
                .pair(Name(b"Marked"), true);
        }
        cat.finish();
        let n = self.pages.len() as i32;
        self.pdf
            .pages(self.tree)
            .kids(self.pages.iter().copied())
            .count(n);
        if let Some(t) = title {
            let info = self.id();
            self.pdf.document_info(info).title(TextStr(t));
        }
        self.pdf.finish()
    }
}

/// Write `s` at (x, y) (PDF coordinates, y up).
fn text(c: &mut Content, font: &[u8], size: f32, x: f32, y: f32, s: &str) {
    c.begin_text();
    c.set_font(Name(font), size);
    c.set_text_matrix([1.0, 0.0, 0.0, 1.0, x, y]);
    c.show(Str(s.as_bytes()));
    c.end_text();
}

fn setup() -> PageSetup {
    PageSetup::for_preset(&find_preset("A5").unwrap())
}

fn styles() -> StyleSheet {
    StyleSheet::book(Pt(10.0))
}

fn words_of(s: &str) -> Vec<String> {
    let mut v: Vec<String> = s.split_whitespace().map(str::to_string).collect();
    v.sort();
    v
}

fn doc_words(doc: &pm_model::doc::Document) -> Vec<String> {
    let mut v: Vec<String> = doc
        .stories
        .iter()
        .flat_map(|s| s.blocks.iter())
        .chain(doc.notes.iter().flat_map(|n| n.blocks.iter()))
        .flat_map(|b| {
            b.text()
                .split_whitespace()
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect();
    v.sort();
    v
}

const PARA_A: [&str; 4] = [
    "The committee met on four occasions during the year and reviewed",
    "every proposal that was submitted by the regional offices before the",
    "deadline. Each proposal was scored against the published criteria and",
    "the results were shared with the applicants in writing.",
];
const PARA_B: [&str; 3] = [
    "Funding was approved for eleven projects, three more than in the",
    "previous year, and the total budget grew by a modest amount that",
    "reflects higher costs for materials and for skilled",
];
const PARA_B2: [&str; 2] = [
    "labour in most of the regions where the projects take place. The",
    "remaining applicants were invited to submit again next spring.",
];

/// Three pages with a running head, folios, a bold heading, body text in a
/// standard font without ToUnicode, a rotated label and a paragraph that
/// continues across a page break.
fn report_pdf() -> Vec<u8> {
    let mut b = Builder::new();
    for page in 1..=3 {
        let mut c = Content::new();
        text(&mut c, b"F1", 9.0, 72.0, 760.0, "Annual Report 2026");
        text(&mut c, b"F1", 9.0, 290.0, 30.0, &format!("Page {page}"));
        let mut y = 700.0;
        match page {
            1 => {
                text(&mut c, b"F2", 18.0, 72.0, y, "Introduction");
                y -= 30.0;
                for l in PARA_A {
                    text(&mut c, b"F1", 11.0, 72.0, y, l);
                    y -= 14.0;
                }
                // Rotated label in the right margin, reading bottom to top.
                c.begin_text();
                c.set_font(Name(b"F1"), 10.0);
                c.set_text_matrix([0.0, 1.0, -1.0, 0.0, 560.0, 300.0]);
                c.show(Str(b"Draft for discussion"));
                c.end_text();
            }
            2 => {
                text(&mut c, b"F2", 14.0, 72.0, y, "Funding decisions");
                // Push the paragraph to the foot of the page so it runs over.
                y = 140.0;
                for l in PARA_B {
                    text(&mut c, b"F1", 11.0, 72.0, y, l);
                    y -= 14.0;
                }
            }
            _ => {
                for l in PARA_B2 {
                    text(&mut c, b"F1", 11.0, 72.0, y, l);
                    y -= 14.0;
                }
            }
        }
        b.page(c, &[]);
    }
    b.finish(Some("Annual Report"))
}

#[test]
fn standard_fonts_furniture_rotation_and_page_joins() {
    let bytes = report_pdf();
    let imp = import_pdf(&bytes, "report.pdf", setup(), styles()).unwrap();
    let doc = &imp.doc;
    assert_eq!(doc.meta.title, "Annual Report");
    // Running head and folios removed from the body and kept as furniture.
    assert!(doc
        .furniture
        .headers
        .iter()
        .any(|h| h == "Annual Report 2026"));
    assert!(doc.furniture.footers.iter().any(|f| f.starts_with("Page")));
    let all: String = doc.stories[0]
        .blocks
        .iter()
        .map(|b| b.text())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!all.contains("Annual Report 2026"), "{all}");
    assert!(!all.contains("Page 2"), "{all}");
    // Headings by size rank.
    let blocks = &doc.stories[0].blocks;
    assert_eq!(blocks[0].role, Role::Heading(1));
    assert_eq!(blocks[0].text(), "Introduction");
    let funding = blocks
        .iter()
        .find(|b| b.text() == "Funding decisions")
        .unwrap();
    assert_eq!(funding.role, Role::Heading(2));
    // Paragraph rejoined across the page break.
    let joined = blocks
        .iter()
        .find(|b| b.text().starts_with("Funding was approved"))
        .unwrap();
    assert!(
        joined.text().contains("skilled labour in most"),
        "{}",
        joined.text()
    );
    assert!(joined.text().ends_with("next spring."));
    // Rotated text kept.
    assert!(all.contains("Draft for discussion"), "{all}");
    // Every body word survives.
    let mut expected = String::from("Introduction Funding decisions Draft for discussion ");
    for l in PARA_A.iter().chain(PARA_B.iter()).chain(PARA_B2.iter()) {
        expected.push_str(l);
        expected.push(' ');
    }
    assert_eq!(doc_words(doc), words_of(&expected));
    // Provenance on every block.
    for b in blocks {
        let p = b.prov.as_ref().unwrap();
        assert!(p.page.is_some() && p.bbox.is_some() && p.confidence.is_some());
        assert!(p.source_style.as_deref().unwrap().contains("Helvetica"));
    }
}

#[test]
fn extract_reports_geometry_and_furniture() {
    let pages = extract(&report_pdf()).unwrap();
    assert_eq!(pages.len(), 3);
    let p1 = &pages[0];
    assert_eq!((p1.width, p1.height), (W, H));
    let heading = p1.blocks.iter().find(|b| b.text == "Introduction").unwrap();
    assert_eq!(heading.kind, BlockKind::Heading(1));
    assert!(heading.bold);
    assert_eq!(heading.font_name, "Helvetica-Bold");
    assert!((heading.font_size - 18.0).abs() < 0.01);
    // Top-left origin: the heading baseline is at 792 - 700 = 92.
    let [x, y, w, h] = heading.bbox;
    assert!((x - 72.0).abs() < 0.5, "{x}");
    assert!(y < 92.0 && y + h > 92.0, "{y} {h}");
    assert!(w > 90.0 && w < 120.0, "{w}");
    let para = &p1.blocks[1];
    assert_eq!(para.lines, 4);
    assert_eq!(para.kind, BlockKind::Body);
    assert!(p1.blocks.iter().any(|b| b.kind == BlockKind::Header));
    assert!(p1.blocks.iter().any(|b| b.kind == BlockKind::PageNumber));
}

#[test]
fn code_footnotes_and_inline_emphasis() {
    let mut b = Builder::new();
    let mut c = Content::new();
    let mut y = 700.0;
    for l in [
        "Results are summarised below, and the method is described",
        "in the appendix. The figures were checked twice.",
    ] {
        text(&mut c, b"F4", 11.0, 72.0, y, l);
        y -= 14.0;
    }
    // A line with an italic word and a footnote reference.
    c.begin_text();
    c.set_font(Name(b"F4"), 11.0);
    c.set_text_matrix([1.0, 0.0, 0.0, 1.0, 72.0, y]);
    c.show(Str(b"This claim is "));
    c.set_font(Name(b"F5"), 11.0);
    c.show(Str(b"disputed"));
    c.set_font(Name(b"F4"), 7.0);
    c.set_rise(4.0);
    c.show(Str(b"1"));
    c.set_rise(0.0);
    c.set_font(Name(b"F4"), 11.0);
    c.show(Str(b" by some readers."));
    c.end_text();
    y -= 30.0;
    for l in ["fn main() {", "    println!(\"hello\");", "}"] {
        text(&mut c, b"F3", 10.0, 90.0, y, l);
        y -= 12.0;
    }
    y -= 20.0;
    text(
        &mut c,
        b"F4",
        11.0,
        72.0,
        y,
        "Back to normal text after the code.",
    );
    // Footnote at the foot of the page.
    c.begin_text();
    c.set_font(Name(b"F4"), 6.0);
    c.set_rise(3.0);
    c.set_text_matrix([1.0, 0.0, 0.0, 1.0, 72.0, 90.0]);
    c.show(Str(b"1"));
    c.set_rise(0.0);
    c.set_font(Name(b"F4"), 8.0);
    c.show(Str(b" See the discussion in chapter four."));
    c.end_text();
    b.page(c, &[]);
    let bytes = b.finish(None);

    let imp = import_pdf(&bytes, "notes.pdf", setup(), styles()).unwrap();
    let doc = &imp.doc;
    let blocks = &doc.stories[0].blocks;
    // Title falls back to the largest text on page 1.
    assert!(!doc.meta.title.is_empty());
    let code = blocks
        .iter()
        .find(|b| b.role == Role::Code)
        .expect("code block");
    assert_eq!(code.text(), "fn main() {\n    println!(\"hello\");\n}");
    // Footnote: a note with its text, referenced from the body.
    assert_eq!(doc.notes.len(), 1, "{:#?}", blocks);
    assert_eq!(doc.notes[0].kind, NoteKind::Footnote);
    assert_eq!(
        doc.notes[0].blocks[0].text(),
        "See the discussion in chapter four."
    );
    let para = blocks
        .iter()
        .find(|b| b.text().contains("This claim"))
        .unwrap();
    assert!(para.runs.iter().any(|r| r.note == Some(doc.notes[0].id)));
    assert_eq!(doc.note_number(doc.notes[0].id), Some(1));
    // Italic word as an emphasis run.
    let it = para.runs.iter().find(|r| r.emphasis.italic).unwrap();
    assert_eq!(it.text.trim(), "disputed");
    assert!(para
        .text()
        .contains("This claim is disputed by some readers."));
    assert!(imp
        .report
        .flags
        .iter()
        .any(|f| f.reason.contains("footnote")));
    assert_eq!(imp.report.notes, 1);
}

/// A fake JPEG: the importer passes DCT data through untouched.
const JPEG: &[u8] = &[
    0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 0xFF,
    0xD9,
];

#[test]
fn images_captions_and_image_only_pages() {
    let mut b = Builder::new();
    let jpeg = b.id();
    {
        let mut im = b.pdf.image_xobject(jpeg, JPEG);
        im.filter(Filter::DctDecode);
        im.width(40).height(30).bits_per_component(8);
        im.color_space().device_rgb();
    }
    let rgb = b.id();
    let samples: Vec<u8> = (0..16u8)
        .flat_map(|i| [i * 16, 255 - i * 16, 128])
        .collect();
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(&samples, 6);
    {
        let mut im = b.pdf.image_xobject(rgb, &packed);
        im.filter(Filter::FlateDecode);
        im.width(4).height(4).bits_per_component(8);
        im.color_space().device_rgb();
    }

    let mut c = Content::new();
    text(
        &mut c,
        b"F4",
        11.0,
        72.0,
        720.0,
        "A page with two pictures on it.",
    );
    c.save_state();
    c.transform([300.0, 0.0, 0.0, 200.0, 72.0, 480.0]);
    c.x_object(Name(b"Im1"));
    c.restore_state();
    text(
        &mut c,
        b"F4",
        9.0,
        72.0,
        465.0,
        "Figure 1. A photograph of the river.",
    );
    c.save_state();
    c.transform([100.0, 0.0, 0.0, 100.0, 72.0, 300.0]);
    c.x_object(Name(b"Im2"));
    c.restore_state();
    text(
        &mut c,
        b"F4",
        11.0,
        72.0,
        260.0,
        "Text after the second picture.",
    );
    b.page(c, &[(b"Im1", jpeg), (b"Im2", rgb)]);
    // Page 2: a scan (image only).
    let mut c = Content::new();
    c.save_state();
    c.transform([500.0, 0.0, 0.0, 700.0, 50.0, 50.0]);
    c.x_object(Name(b"Im1"));
    c.restore_state();
    b.page(c, &[(b"Im1", jpeg)]);
    let bytes = b.finish(None);

    let imp = import_pdf(&bytes, "pics.pdf", setup(), styles()).unwrap();
    let doc = &imp.doc;
    let blocks = &doc.stories[0].blocks;
    let roles: Vec<Role> = blocks.iter().map(|b| b.role).collect();
    assert_eq!(
        roles,
        vec![
            Role::Paragraph,
            Role::Figure,
            Role::Figure,
            Role::Paragraph,
            Role::Figure
        ],
        "{blocks:#?}"
    );
    // Caption merged into its figure.
    assert_eq!(blocks[1].text(), "Figure 1. A photograph of the river.");
    let f1 = blocks[1].figure.as_ref().unwrap();
    let a1 = doc.asset(f1.asset).unwrap();
    assert_eq!(a1.mime, "image/jpeg");
    assert_eq!(a1.bytes.as_slice(), JPEG);
    assert_eq!((a1.width_px, a1.height_px), (40, 30));
    let f2 = blocks[2].figure.as_ref().unwrap();
    let a2 = doc.asset(f2.asset).unwrap();
    assert_eq!(a2.mime, "image/png");
    assert!(a2.bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!((a2.width_px, a2.height_px), (4, 4));
    // The same JPEG on page 2 is shared, not duplicated.
    assert_eq!(doc.assets.len(), 2);
    assert_eq!(imp.report.image_only_pages, vec![2]);
    assert!(imp.report.warnings.iter().any(|w| w.contains("OCR")));
    assert_eq!(imp.report.figures, 3);
    let pages = extract(&bytes).unwrap();
    assert!(pages[1].image_only && !pages[0].image_only);
    assert_eq!(pages[0].images.len(), 2);
    assert_eq!(pages[0].images[0].width_px, 40);
}

#[test]
fn tagged_structure_gives_roles_and_order() {
    let mut b = Builder::new();
    let root = b.id();
    b.struct_root = Some(root);
    let doc_el = b.id();
    let h1 = b.id();
    let p1 = b.id();
    let p2 = b.id();
    let list = b.id();
    let li = b.id();
    let lbody = b.id();
    let page_ref = Ref::new(b.next + 1); // the next id is the page

    let mut c = Content::new();
    // Heading at body size: only the tag says it is a heading.
    let mc = |c: &mut Content, tag: &[u8], id: i32| {
        c.begin_marked_content_with_properties(Name(tag))
            .properties()
            .pair(Name(b"MCID"), id);
    };
    mc(&mut c, b"H1", 0);
    text(&mut c, b"F4", 11.0, 72.0, 700.0, "Scope of the study");
    c.end_marked_content();
    // Second paragraph drawn above the first: the tags say which comes first.
    mc(&mut c, b"P", 2);
    text(
        &mut c,
        b"F4",
        11.0,
        72.0,
        660.0,
        "Second paragraph, placed higher.",
    );
    c.end_marked_content();
    mc(&mut c, b"P", 1);
    text(
        &mut c,
        b"F4",
        11.0,
        72.0,
        600.0,
        "First paragraph in the logical order.",
    );
    c.end_marked_content();
    mc(&mut c, b"LBody", 3);
    text(
        &mut c,
        b"F4",
        11.0,
        90.0,
        560.0,
        "An item without a visible marker.",
    );
    c.end_marked_content();
    // An artifact in the page body band is not body text either.
    c.begin_marked_content(Name(b"Artifact"));
    text(&mut c, b"F4", 8.0, 72.0, 20.0, "Confidential");
    c.end_marked_content();
    let page = b.page(c, &[]);
    assert_eq!(page, page_ref);

    let elem = |pdf: &mut Pdf, id: Ref, s: &[u8], parent: Ref, k: Option<i32>, kids: &[Ref]| {
        let mut d = pdf.indirect(id).dict();
        d.pair(Name(b"Type"), Name(b"StructElem"));
        d.pair(Name(b"S"), Name(s));
        d.pair(Name(b"P"), parent);
        d.pair(Name(b"Pg"), page_ref);
        match k {
            Some(m) => {
                d.pair(Name(b"K"), m);
            }
            None => {
                d.insert(Name(b"K")).array().items(kids.iter().copied());
            }
        }
    };
    elem(
        &mut b.pdf,
        doc_el,
        b"Document",
        root,
        None,
        &[h1, p1, p2, list],
    );
    elem(&mut b.pdf, h1, b"H1", doc_el, Some(0), &[]);
    elem(&mut b.pdf, p1, b"P", doc_el, Some(1), &[]);
    elem(&mut b.pdf, p2, b"P", doc_el, Some(2), &[]);
    elem(&mut b.pdf, list, b"L", doc_el, None, &[li]);
    elem(&mut b.pdf, li, b"LI", list, None, &[lbody]);
    elem(&mut b.pdf, lbody, b"LBody", li, Some(3), &[]);
    {
        let mut r = b.pdf.indirect(root).dict();
        r.pair(Name(b"Type"), Name(b"StructTreeRoot"));
        r.pair(Name(b"K"), doc_el);
    }
    let bytes = b.finish(None);

    let imp = import_pdf(&bytes, "tagged.pdf", setup(), styles()).unwrap();
    let blocks = &imp.doc.stories[0].blocks;
    let got: Vec<(Role, String)> = blocks.iter().map(|b| (b.role, b.text())).collect();
    assert_eq!(
        got,
        vec![
            (Role::Heading(1), "Scope of the study".to_string()),
            (
                Role::Paragraph,
                "First paragraph in the logical order.".to_string()
            ),
            (
                Role::Paragraph,
                "Second paragraph, placed higher.".to_string()
            ),
            (
                Role::ListItem {
                    level: 1,
                    ordered: false
                },
                "An item without a visible marker.".to_string()
            ),
        ]
    );
    assert_eq!(
        blocks[0].prov.as_ref().unwrap().labelled_by.as_deref(),
        Some("pdf-tags")
    );
    assert!(imp
        .doc
        .furniture
        .footers
        .iter()
        .any(|f| f == "Confidential"));
}

#[test]
fn malformed_input_is_an_error_not_a_panic() {
    assert!(import_pdf(b"", "x.pdf", setup(), styles()).is_err());
    assert!(import_pdf(b"hello world, not a pdf at all", "x.pdf", setup(), styles()).is_err());
    let mut junk = b"%PDF-1.7\n".to_vec();
    junk.extend((0..5000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8));
    assert!(extract(&junk).is_err());
    // Every truncation of a valid file either imports or fails cleanly.
    let bytes = report_pdf();
    for cut in (0..bytes.len()).step_by(97) {
        let _ = extract(&bytes[..cut]);
        let _ = import_pdf(&bytes[..cut], "cut.pdf", setup(), styles());
    }
    // Corrupt bytes in the middle of the file.
    let mut bad = bytes.clone();
    for i in (200..bad.len()).step_by(53) {
        bad[i] ^= 0x5A;
    }
    let _ = import_pdf(&bad, "bad.pdf", setup(), styles());
}
