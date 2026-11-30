//! Round trips through the workspace's own layout engine and PDF writer: the
//! importer must recover structure (headings with their relative levels, lists,
//! paragraphs rejoined across columns and pages), remove folios, and never lose
//! a word.

mod common;

use common::*;
use pm_model::doc::{Document, Emphasis, Role, Run};
use pm_pdfin::{extract, import_pdf, BlockKind};

/// (role, text) of every block, with quotes read back as paragraphs (the
/// importer does not detect quotes yet).
fn outline(doc: &Document) -> Vec<(Role, String)> {
    doc.stories[0]
        .blocks
        .iter()
        .map(|b| {
            let role = match b.role {
                Role::BlockQuote => Role::Paragraph,
                r => r,
            };
            (role, b.text())
        })
        .collect()
}

fn assert_same_outline(src: &Document, got: &Document) {
    let a = outline(src);
    let b = outline(got);
    for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
        assert_eq!(x, y, "block {i} differs");
    }
    assert_eq!(a.len(), b.len(), "block count");
}

fn assert_no_words_lost(src: &Document, got: &Document) {
    let (missing, extra) = word_diff(&words(src), &words(got));
    assert!(
        missing.is_empty() && extra.is_empty(),
        "missing {missing:?}\nextra {extra:?}"
    );
}

#[test]
fn one_column_book_round_trip() {
    let (bytes, pages, src) = markdown_pdf(WELCOME, "A5", 1, 10.0);
    assert!(pages >= 3);
    let imp = import_pdf(&bytes, "welcome.pdf", setup("A5", 1), styles(10.0)).unwrap();
    assert_same_outline(&src, &imp.doc);
    assert_no_words_lost(&src, &imp.doc);
    // Folios went to the furniture, not the body.
    assert!(!imp.doc.furniture.footers.is_empty());
    assert!(imp.doc.stories[0]
        .blocks
        .iter()
        .all(|b| b.text().parse::<u32>().is_err()));
    assert_eq!(imp.doc.meta.title, "The Art of the Page");
    assert_eq!(imp.report.headings, 5);
    assert_eq!(imp.report.list_items, 7);
    assert!(imp.report.flags.is_empty(), "{:?}", imp.report.flags);
    // Numbered list keeps its start.
    let first_numbered = imp.doc.stories[0]
        .blocks
        .iter()
        .find(|b| matches!(b.role, Role::ListItem { ordered: true, .. }))
        .unwrap();
    assert_eq!(first_numbered.list_start, Some(1));
}

#[test]
fn two_column_round_trip() {
    let md = format!(
        "{WELCOME}\n\n{}",
        WELCOME.replace("# The Art of the Page", "")
    );
    let (bytes, pages, src) = markdown_pdf(&md, "A4", 2, 9.0);
    assert!(pages >= 2, "{pages}");
    let imp = import_pdf(&bytes, "two.pdf", setup("A4", 2), styles(9.0)).unwrap();
    let ex = extract(&bytes).unwrap();
    assert!(
        ex[0].blocks.iter().any(|b| b.column == Some(1)),
        "second column detected"
    );
    assert_same_outline(&src, &imp.doc);
    assert_no_words_lost(&src, &imp.doc);
}

#[test]
fn three_narrow_columns_dehyphenate() {
    // Narrow measures force many hyphenated line ends.
    let (bytes, _, src) = markdown_pdf(WELCOME, "A4", 3, 10.0);
    let imp = import_pdf(&bytes, "three.pdf", setup("A4", 3), styles(10.0)).unwrap();
    assert_no_words_lost(&src, &imp.doc);
    assert_same_outline(&src, &imp.doc);
}

#[test]
fn letter_and_small_pages() {
    for (preset, size) in [("Letter", 11.0), ("A6", 8.0), ("6 × 9 in", 10.5)] {
        let (bytes, _, src) = markdown_pdf(WELCOME, preset, 1, size);
        let imp = import_pdf(&bytes, "x.pdf", setup(preset, 1), styles(size)).unwrap();
        assert_no_words_lost(&src, &imp.doc);
        assert_same_outline(&src, &imp.doc);
        if preset == "A6" {
            // Small pages get chapter-title running heads (in capitals): they
            // are furniture, not body text.
            assert!(
                imp.doc
                    .furniture
                    .headers
                    .iter()
                    .any(|h| h.starts_with("CHAPTER")),
                "{:?}",
                imp.doc.furniture
            );
        }
    }
}

#[test]
fn inline_emphasis_becomes_runs() {
    let mut doc = Document::new(setup("A5", 1), styles(10.0));
    let s = doc.add_story();
    let bold = Emphasis {
        bold: true,
        ..Emphasis::default()
    };
    let italic = Emphasis {
        italic: true,
        ..Emphasis::default()
    };
    doc.push_block(s, Role::Heading(1), vec![Run::plain("Emphasis")]);
    doc.push_block(
        s,
        Role::Paragraph,
        vec![
            Run::plain("Plain words come first, then "),
            Run::styled("strongly bold", bold),
            Run::plain(" words and some "),
            Run::styled("italic ones", italic),
            Run::plain(" before the paragraph ends quietly."),
        ],
    );
    let (bytes, _) = pdf_of(&doc, "Emphasis test");
    let imp = import_pdf(&bytes, "e.pdf", setup("A5", 1), styles(10.0)).unwrap();
    assert_eq!(imp.doc.meta.title, "Emphasis test");
    let p = &imp.doc.stories[0].blocks[1];
    assert_eq!(p.text(), doc.stories[0].blocks[1].text());
    let b: Vec<&str> = p
        .runs
        .iter()
        .filter(|r| r.emphasis.bold)
        .map(|r| r.text.trim())
        .collect();
    let i: Vec<&str> = p
        .runs
        .iter()
        .filter(|r| r.emphasis.italic)
        .map(|r| r.text.trim())
        .collect();
    assert_eq!(b, vec!["strongly bold"]);
    assert_eq!(i, vec!["italic ones"]);
    // The heading's bold comes from its style, not from emphasis runs.
    assert!(imp.doc.stories[0].blocks[0]
        .runs
        .iter()
        .all(|r| !r.emphasis.bold));
}

#[test]
fn extract_gives_blocks_with_geometry() {
    let (bytes, pages, _) = markdown_pdf(WELCOME, "A5", 1, 10.0);
    let ex = extract(&bytes).unwrap();
    assert_eq!(ex.len(), pages);
    let first = &ex[0].blocks[0];
    assert_eq!(first.text, "The Art of the Page");
    assert_eq!(first.kind, BlockKind::Heading(1));
    assert!((first.font_size - 20.0).abs() < 0.1, "{}", first.font_size);
    assert!(first.bold);
    for p in &ex {
        assert!(p.blocks.iter().any(|b| b.kind == BlockKind::PageNumber));
        for b in &p.blocks {
            let [x, y, w, h] = b.bbox;
            assert!(x >= 0.0 && y >= 0.0 && w > 0.0 && h > 0.0);
            assert!(x + w <= p.width + 0.5 && y + h <= p.height + 0.5);
        }
    }
}

/// Speed: a long book imports quickly (target: 100 text pages well under 1 s in
/// release; debug builds are much slower, so the bound here is loose).
#[test]
fn hundred_pages_import_fast() {
    let md = WELCOME.repeat(40);
    let (bytes, pages, src) = markdown_pdf(&md, "A5", 1, 10.0);
    assert!(pages >= 100, "{pages}");
    let t = std::time::Instant::now();
    let imp = import_pdf(&bytes, "long.pdf", setup("A5", 1), styles(10.0)).unwrap();
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    eprintln!("imported {pages} pages in {ms:.0} ms");
    assert_no_words_lost(&src, &imp.doc);
    assert!(ms < 30_000.0);
}
