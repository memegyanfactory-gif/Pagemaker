//! Sniffing (IMP-02), ODT, RTF, HTML and image import, and robustness against
//! truncated or garbage input.

mod common;

use common::*;
use pm_import::sniff;
use pm_model::doc::{NoteKind, Role};
use pm_model::import::SourceKind;

fn odt(content: &str, styles: Option<&str>) -> Vec<u8> {
    let mut files: Vec<(&str, &[u8])> = vec![
        ("mimetype", b"application/vnd.oasis.opendocument.text"),
        ("content.xml", content.as_bytes()),
    ];
    if let Some(s) = styles {
        files.push(("styles.xml", s.as_bytes()));
    }
    zip(&files)
}

const ODT_NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0""#;

#[test]
fn sniffing_by_content() {
    let docx = zip(&[("word/document.xml", b"<w:document/>")]);
    assert_eq!(sniff(&docx, "whatever.bin"), Some(SourceKind::Docx));
    let o = odt("<office:document-content/>", None);
    assert_eq!(sniff(&o, "x.zip"), Some(SourceKind::Odt));
    assert_eq!(sniff(b"%PDF-1.7\n...", "a.txt"), Some(SourceKind::Pdf));
    assert_eq!(sniff(b"{\\rtf1\\ansi hi}", "a.txt"), Some(SourceKind::Rtf));
    assert_eq!(
        sniff(
            &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0, 0],
            "a.docx"
        ),
        Some(SourceKind::Doc)
    );
    assert_eq!(sniff(&png(1, 1), "a.md"), Some(SourceKind::Image));
    assert_eq!(sniff(b"\xFF\xD8\xFF\xE0rest", "a"), Some(SourceKind::Image));
    assert_eq!(
        sniff(b"<!DOCTYPE html><html><body>x</body></html>", "a.txt"),
        Some(SourceKind::Html)
    );
    assert_eq!(sniff(b"plain words", "a.md"), Some(SourceKind::Markdown));
    assert_eq!(
        sniff(b"# Title\n\nplain words", "a.txt"),
        Some(SourceKind::Text)
    );
    assert_eq!(
        sniff(b"# Title\n\n```\ncode\n```\n", "README"),
        Some(SourceKind::Markdown)
    );
    assert_eq!(sniff(b"just some words", "notes"), Some(SourceKind::Text));
    assert_eq!(
        sniff(&[0u8, 1, 2, 3, 4, 5, 6, 7, 0, 0, 3, 1], "x.bin"),
        None
    );
    assert_eq!(sniff(&zip(&[("other.txt", b"x")]), "a.docx"), None);
}

#[test]
fn pdf_and_doc_are_refused_clearly() {
    let e = pm_import::import(b"%PDF-1.4 x", "a.pdf", setup(), sheet()).unwrap_err();
    assert_eq!(e.0, "pdf handled by pm-pdfin");
    let doc = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0, 0];
    let e = pm_import::import(&doc, "a.doc", setup(), sheet()).unwrap_err();
    assert!(
        e.0.contains(".doc") && e.0.contains("LibreOffice"),
        "{}",
        e.0
    );
}

#[test]
fn image_file_becomes_one_figure() {
    let imp = import(&png(800, 600), "photo.png");
    assert_eq!(imp.kind, SourceKind::Image);
    assert_eq!(roles(&imp.doc), vec![Role::Figure]);
    assert_eq!(imp.doc.assets[0].width_px, 800);
    assert_eq!(imp.doc.meta.title, "photo");
    assert_eq!(imp.report.figures, 1);
}

#[test]
fn odt_structure() {
    let content = format!(
        r#"<?xml version="1.0"?><office:document-content {ODT_NS}>
<office:automatic-styles>
  <style:style style:name="T1" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style>
  <style:style style:name="T2" style:family="text"><style:text-properties fo:font-style="italic" style:text-position="super 58%"/></style:style>
  <text:list-style style:name="L1"><text:list-level-style-number text:level="1" style:num-format="1"/><text:list-level-style-bullet text:level="2"/></text:list-style>
</office:automatic-styles>
<office:body><office:text>
  <text:sequence-decls><text:sequence-decl text:name="Figure"/></text:sequence-decls>
  <text:h text:outline-level="1">Odt Heading</text:h>
  <text:p>Plain <text:span text:style-name="T1">bold</text:span> and <text:span text:style-name="T2">sup</text:span><text:s text:c="2"/>spaced<text:tab/>tab <text:a xlink:href="https://example.org">link</text:a>.</text:p>
  <text:p>Has a note<text:note text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>Odt note body.</text:p></text:note-body></text:note> here.</text:p>
  <text:list text:style-name="L1">
    <text:list-item><text:p>First item</text:p>
      <text:list><text:list-item><text:p>Nested bullet</text:p></text:list-item></text:list>
    </text:list-item>
    <text:list-item><text:p>Second item</text:p></text:list-item>
  </text:list>
  <table:table table:name="T"><table:table-column table:number-columns-repeated="2"/>
    <table:table-header-rows><table:table-row><table:table-cell><text:p>H1</text:p></table:table-cell><table:table-cell><text:p>H2</text:p></table:table-cell></table:table-row></table:table-header-rows>
    <table:table-row><table:table-cell table:number-columns-spanned="2"><text:p>Spanning</text:p></table:table-cell><table:covered-table-cell/></table:table-row>
  </table:table>
  <text:p text:style-name="Quotations">Quoted words</text:p>
</office:text></office:body></office:document-content>"#
    );
    let styles = format!(
        r#"<?xml version="1.0"?><office:document-styles {ODT_NS}><office:styles><style:style style:name="Quotations" style:display-name="Quotations" style:family="paragraph"/></office:styles><office:master-styles><style:master-page style:name="Standard"><style:header><text:p>Odt Running Head</text:p></style:header><style:footer><text:p>Odt Footer</text:p></style:footer></style:master-page></office:master-styles></office:document-styles>"#
    );
    let imp = import(&odt(&content, Some(&styles)), "file.odt");
    assert_eq!(imp.kind, SourceKind::Odt);
    let doc = &imp.doc;
    assert_eq!(
        roles(doc),
        vec![
            Role::Heading(1),
            Role::Paragraph,
            Role::Paragraph,
            Role::ListItem {
                level: 1,
                ordered: true
            },
            Role::ListItem {
                level: 2,
                ordered: false
            },
            Role::ListItem {
                level: 1,
                ordered: true
            },
            Role::Table,
            Role::BlockQuote,
        ]
    );
    let b = &doc.stories[0].blocks;
    assert_eq!(b[1].text(), "Plain bold and sup  spaced\ttab link.");
    assert!(b[1]
        .runs
        .iter()
        .any(|r| r.text == "bold" && r.emphasis.bold));
    assert!(b[1]
        .runs
        .iter()
        .any(|r| r.text == "sup" && r.emphasis.italic && r.emphasis.superscript));
    assert!(b[1]
        .runs
        .iter()
        .any(|r| r.text == "link" && r.link.as_deref() == Some("https://example.org")));
    let n = b[2].runs.iter().find_map(|r| r.note).unwrap();
    assert_eq!(doc.note(n).unwrap().blocks[0].text(), "Odt note body.");
    assert_eq!(doc.note(n).unwrap().kind, NoteKind::Footnote);
    assert_eq!(b[2].text(), "Has a note here.");
    let t = b[6].table.as_ref().unwrap();
    assert!(t.rows[0].header);
    assert_eq!(t.rows[1].cells[0].colspan, 2);
    assert_eq!(doc.furniture.headers, vec!["Odt Running Head"]);
    assert_eq!(doc.furniture.footers, vec!["Odt Footer"]);
    assert_eq!(doc.meta.title, "Odt Heading");
    assert_ids_unique(doc);
}

#[test]
fn rtf_basics() {
    let src = br#"{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0 Times New Roman;}}{\colortbl;\red0\green0\blue0;}
{\stylesheet{\s0 Normal;}{\s1\b heading 1;}}
{\info{\title Hidden info title}}
{\header Rtf Running Head\par}
\pard\s1 Rtf Heading\par
\pard Plain {\b bold} and {\i italic}\line next line with caf\'e9 and EURO euro.\par
{\*\unknowndest secret stuff}Visible after.\par
Footnote here{\super\chftn}{\footnote\pard\plain{\super\chftn} Rtf note text.}\par
\trowd\cellx1000\cellx2000\intbl A1\cell B1\cell\row
\pard After table.\par
{\pict\pngblip 89504e47}
}"#;
    // A Unicode escape for the euro sign, followed by its one-byte fallback.
    let euro = format!("{}u8364?", '\\');
    let src = String::from_utf8(src.to_vec())
        .unwrap()
        .replace("EURO", &euro);
    let imp = import(src.as_bytes(), "doc.rtf");
    assert_eq!(imp.kind, SourceKind::Rtf);
    let doc = &imp.doc;
    assert_eq!(
        roles(doc),
        vec![
            Role::Heading(1),
            Role::Paragraph,
            Role::Paragraph,
            Role::Paragraph,
            Role::Table,
            Role::Paragraph
        ]
    );
    let t = texts(doc);
    assert_eq!(t[0], "Rtf Heading");
    assert_eq!(
        t[1],
        "Plain bold and italic next line with café and € euro."
    );
    assert!(doc.stories[0].blocks[1]
        .runs
        .iter()
        .any(|r| r.text == "bold" && r.emphasis.bold));
    assert_eq!(t[2], "Visible after.");
    assert_eq!(t[3], "Footnote here");
    assert_eq!(doc.notes.len(), 1);
    assert_eq!(doc.notes[0].blocks[0].text(), "Rtf note text.");
    assert_eq!(t[4], "A1\tB1");
    assert_eq!(t[5], "After table.");
    assert_eq!(doc.furniture.headers, vec!["Rtf Running Head"]);
    let all = all_text(doc);
    assert!(!all.contains("secret") && !all.contains("Times") && !all.contains("Hidden"));
}

#[test]
fn html_basics() {
    let src = r#"<!DOCTYPE html><html><head><title>Html Title</title><style>p{color:red}</style><script>var x = "<p>no</p>";</script></head>
<body><h1>Main &amp; Heading</h1>
<p>Some <b>bold</b>, <em>italic</em> and <a href="https://x.org">linked</a> text&nbsp;here.</p>
<ul><li>One</li><li>Two<ol start="4"><li>Four</li></ol></li></ul>
<blockquote><p>Quoted</p></blockquote>
<pre>line 1
  line 2</pre>
<table><tr><th>H</th><th>I</th></tr><tr><td colspan="2">Cell</td></tr></table>
<p><img src="missing.png" alt="Alt text"></p>
<!-- a comment -->
</body></html>"#;
    let imp = import(src.as_bytes(), "page.html");
    assert_eq!(imp.kind, SourceKind::Html);
    let doc = &imp.doc;
    assert_eq!(doc.meta.title, "Html Title");
    assert_eq!(
        roles(doc),
        vec![
            Role::Heading(1),
            Role::Paragraph,
            Role::ListItem {
                level: 1,
                ordered: false
            },
            Role::ListItem {
                level: 1,
                ordered: false
            },
            Role::ListItem {
                level: 2,
                ordered: true
            },
            Role::BlockQuote,
            Role::Code,
            Role::Table,
            Role::Paragraph,
        ]
    );
    let t = texts(doc);
    assert_eq!(t[0], "Main & Heading");
    assert_eq!(t[1], "Some bold, italic and linked text\u{a0}here.");
    assert_eq!(doc.stories[0].blocks[4].list_start, Some(4));
    assert_eq!(t[6], "line 1\n  line 2");
    let tb = doc.stories[0].blocks[7].table.as_ref().unwrap();
    assert!(tb.rows[0].header && !tb.rows[1].header);
    assert_eq!(tb.rows[1].cells[0].colspan, 2);
    assert_eq!(t[8], "Alt text");
    assert!(!all_text(doc).contains("color") && !all_text(doc).contains("var x"));
}

/// A tiny deterministic generator for fuzz-style tests.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }
}

fn sample_docx() -> Vec<u8> {
    let doc = r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hello world, this is a sample document.</w:t></w:r></w:p><w:tbl><w:tr><w:tc><w:p><w:r><w:t>cell</w:t></w:r></w:p></w:tc></w:tr></w:tbl></w:body></w:document>"#;
    zip(&[("word/document.xml", doc.as_bytes())])
}

#[test]
fn truncated_docx_is_an_error_never_a_panic() {
    let full = sample_docx();
    assert!(pm_import::import(&full, "s.docx", setup(), sheet()).is_ok());
    for len in 0..full.len() {
        let r = pm_import::import(&full[..len], "s.docx", setup(), sheet());
        // Fewer than 4 bytes is not recognisable as a zip at all (it reads as text).
        if len >= 4 {
            assert!(r.is_err(), "truncated to {len} bytes still imported");
        }
    }
}

#[test]
fn broken_xml_inside_a_valid_zip_is_an_error() {
    let doc = r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Hello"#;
    let bytes = zip(&[("word/document.xml", doc.as_bytes())]);
    assert!(pm_import::import(&bytes, "b.docx", setup(), sheet()).is_err());
    let bytes = zip(&[("word/document.xml", b"\x00\x01garbage<<<>>>")]);
    assert!(pm_import::import(&bytes, "b.docx", setup(), sheet()).is_err());
    let o = odt(
        "<office:document-content><office:body><office:text><text:p>",
        None,
    );
    assert!(pm_import::import(&o, "b.odt", setup(), sheet()).is_err());
}

#[test]
fn garbage_never_panics() {
    let mut rng = Lcg(42);
    let names = [
        "g.docx", "g.md", "g.txt", "g.rtf", "g.html", "g.odt", "g.png", "g",
    ];
    let prefixes: [&[u8]; 8] = [
        b"",
        b"PK\x03\x04",
        b"{\\rtf1 ",
        b"<html>",
        b"\x89PNG\r\n\x1a\n",
        b"\xFF\xFE",
        b"# ",
        b"%PDF-",
    ];
    for round in 0..400 {
        let len = (rng.next() % 600) as usize;
        let mut bytes: Vec<u8> = prefixes[round % prefixes.len()].to_vec();
        let printable = round % 3 == 0;
        for _ in 0..len {
            let b = rng.next() as u8;
            bytes.push(if printable { b' ' + b % 95 } else { b });
        }
        let name = names[round % names.len()];
        // Must return (Ok or Err) without panicking.
        let _ = pm_import::import(&bytes, name, setup(), sheet());
        let _ = sniff(&bytes, name);
    }
    // Random flips inside a real package.
    let full = sample_docx();
    for _ in 0..300 {
        let mut b = full.clone();
        for _ in 0..4 {
            let i = (rng.next() as usize) % b.len();
            b[i] = rng.next() as u8;
        }
        let _ = pm_import::import(&b, "f.docx", setup(), sheet());
    }
    // Deeply nested RTF and HTML.
    let deep = format!("{{\\rtf1 {}x{}", "{".repeat(5000), "}".repeat(5000));
    let _ = pm_import::import(deep.as_bytes(), "d.rtf", setup(), sheet());
    let deep = "<div>".repeat(20000);
    let _ = pm_import::import(deep.as_bytes(), "d.html", setup(), sheet());
}

#[test]
fn deeply_nested_docx_is_rejected_not_overflowed() {
    let inner = "<w:tbl><w:tr><w:tc>".repeat(200);
    let close = "</w:tc></w:tr></w:tbl>".repeat(200);
    let doc = format!(
        r#"<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{inner}<w:p/>{close}</w:body></w:document>"#
    );
    let bytes = zip(&[("word/document.xml", doc.as_bytes())]);
    assert!(pm_import::import(&bytes, "deep.docx", setup(), sheet()).is_err());
}
