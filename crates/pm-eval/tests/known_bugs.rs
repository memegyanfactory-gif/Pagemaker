//! Bugs found by the evaluation harness, as failing tests (ignored so CI stays
//! green). Each asserts the *correct* behaviour; when a bug is fixed, remove
//! its `#[ignore]` and raise the matching floor in `quality.rs`.
//! Run them with `cargo test -p pm-eval --release --test known_bugs -- --ignored`.

use pm_eval::corpus::{build, recipes, Sample};
use pm_eval::emit::pdf::{fonts, lay_out};
use pm_eval::eval::import;
use pm_model::doc::{Document, Role, Run, StyleSheet};
use pm_model::page::{find_preset, PageSetup};
use pm_model::Pt;
use pm_pdfin::BlockKind;

fn sample(name: &str) -> Sample {
    build(
        &recipes()
            .into_iter()
            .find(|r| r.name == name)
            .expect("recipe"),
    )
}

fn imported(name: &str) -> (Sample, Document) {
    let s = sample(name);
    let d = import(&s).expect("import");
    (s, d)
}

fn texts(d: &Document) -> Vec<String> {
    d.stories[0].blocks.iter().map(|b| b.text()).collect()
}

fn one_paragraph(text: &str) -> Document {
    let mut d = Document::new(
        PageSetup::for_preset(&find_preset("A5").unwrap()),
        StyleSheet::book(Pt(10.0)),
    );
    let s = d.add_story();
    d.push_block(s, Role::Paragraph, vec![Run::plain(text)]);
    d
}

/// pm-text: `syllables()` calls `hypher::hyphenate` (built without `alloc`)
/// on any all-letter word of 5+ letters; hypher panics on words over 45 bytes,
/// so a long word (a German compound, a run-together URL slug, or the output of
/// the PDF line-interleaving bug below) crashes layout and the app.
#[test]
#[ignore]
fn layout_survives_a_word_longer_than_45_bytes() {
    let word = "Pneumonoultramicroscopicsilicovolcanoconiosisxyz"; // 48 letters
    let d = one_paragraph(&format!("A short sentence with {word} in it."));
    let r = std::panic::catch_unwind(|| lay_out(&d).pages.len());
    assert!(r.is_ok(), "layout panicked on a 48-letter word");
}

/// pm-pdfin: a footnote reference mark at the end of a full justified line is
/// split off as its own body block (it sits outside the measure and above the
/// baseline), which cuts the paragraph in two, defeats de-hyphenation of the
/// line before ("bar-" + "rel," stays "bar" "rel"), leaves a stray "8"
/// paragraph and the footnote unlinked. pdf-05 page 4, first paragraph.
#[test]
#[ignore]
fn footnote_mark_at_line_end_stays_in_its_paragraph() {
    for name in [
        "pdf-05-letter-2col-academic",
        "pdf-18-a3-3col-book",
        "pdf-29-letter-3col-academic",
    ] {
        let (_, d) = imported(name);
        let stray: Vec<String> = texts(&d)
            .into_iter()
            .filter(|t| !t.trim().is_empty() && t.trim().chars().all(|c| c.is_ascii_digit()))
            .collect();
        assert!(
            stray.is_empty(),
            "{name}: stray note-mark paragraphs {stray:?}"
        );
    }
    let (s, d) = imported("pdf-05-letter-2col-academic");
    assert!(texts(&s.truth)
        .iter()
        .any(|t| t.contains("before a restless barrel, but a binding")));
    assert!(texts(&d)
        .iter()
        .any(|t| t.contains("before a restless barrel, but a binding")));
}

/// pm-pdfin: two consecutive lines are merged into one line and their glyphs
/// sorted by x, producing words like "smoatrhkesmthoedmesettbhroiddgineto…".
/// Seen at the top of column 2 on page 1 of pdf-16 (a list item continued from
/// column 1, lines at baselines 83.0 and 93.3, 7 pt type) and in code blocks
/// of pdf-06 ("hpeuisghh" = "push" + "height").
#[test]
#[ignore]
fn consecutive_lines_are_not_interleaved() {
    let (s, d) = imported("pdf-16-a4-3col-report");
    let phrase = "so the modest bridge of the meadow marks the method into the kitchen";
    assert!(texts(&s.truth).join("\n").contains(phrase));
    let all = texts(&d).join("\n");
    assert!(all.contains(phrase), "list item continuation garbled");
    let (_, d) = imported("pdf-06-a4-3col-book");
    let long: Vec<String> = pm_eval::metrics::body_text(&d)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 20)
        .map(str::to_string)
        .collect();
    assert!(long.is_empty(), "interleaved words {long:?}");
}

/// pm-pdfin: several footnotes stacked at the foot of a page come back as one
/// footnote block ("1 Dmitri guides … / 2 Sami settled …"); only the first
/// becomes a note, the others' marks stay in its text and their references
/// are left unlinked. pdf-03 (6 × 9 in, Book) page 3: 14 notes → 6.
#[test]
#[ignore]
fn stacked_footnotes_are_split_into_notes() {
    for (name, n) in [("pdf-03-69in-1col-book", 14), ("pdf-28-a3-3col-report", 14)] {
        let (s, d) = imported(name);
        assert_eq!(s.truth.notes.len(), n);
        assert_eq!(d.notes.len(), n, "{name}: notes found");
    }
}

/// pm-pdfin: the book-title running head on left-hand pages of a facing-page
/// Book layout ("COMPASS AND TOWER" at x = 68, y = 45, 7.5 pt, on pages 2, 4,
/// 6, 8 of pdf-00) is classified as body text, not a header. It lands in the
/// body four times and splits the paragraph that runs over the page turn, so
/// "type-" / "face" is not re-joined (the word "typeface" is lost).
#[test]
#[ignore]
fn verso_running_heads_are_removed() {
    let (s, d) = imported("pdf-00-a4-1col-book");
    assert_eq!(s.truth.meta.title, "Compass and Tower");
    assert!(texts(&s.truth).join(" ").contains("A rare typeface"));
    let t = texts(&d);
    assert!(
        !t.iter().any(|x| x == "COMPASS AND TOWER"),
        "running head in body"
    );
    assert!(t.join(" ").contains("A rare typeface"));
}

/// pm-pdfin: on the last page of a 3-column layout whose third column is empty
/// (pdf-16 page 3) the column split is not found: the running head is classed
/// as body, lines of columns 1 and 2 are interleaved by height, and second
/// lines of footnotes become body blocks.
#[test]
#[ignore]
fn partly_filled_last_page_keeps_its_columns() {
    let s = sample("pdf-16-a4-3col-report");
    let pages = pm_pdfin::extract(&s.bytes).expect("extract");
    let p3 = &pages[2];
    assert!(
        p3.blocks.iter().any(|b| b.kind == BlockKind::Header),
        "running head not found on page 3"
    );
    assert!(
        p3.blocks.iter().any(|b| b.column == Some(1)),
        "second column not found"
    );
}

/// pm-pdfin: Academic level-4 headings (italic, body size, not bold, on their
/// own line) are joined to the following paragraph ("Cover and Evidence The
/// language collects …"). pdf-02 and every Academic PDF.
#[test]
#[ignore]
fn italic_run_in_headings_are_not_merged_into_the_paragraph() {
    let (s, d) = imported("pdf-02-letter-1col-academic");
    assert!(s.truth.stories[0]
        .blocks
        .iter()
        .any(|b| b.role == Role::Heading(4) && b.text() == "Cover and Evidence"));
    assert!(d.stories[0]
        .blocks
        .iter()
        .any(|b| b.role.is_heading() && b.text() == "Cover and Evidence"));
}

/// pm-pdfin has no table detection: every table comes back as one paragraph
/// per cell or row (no text is lost). Feature gap, IMP-16.
#[test]
#[ignore]
fn pdf_tables_are_detected() {
    let (_, d) = imported("pdf-00-a4-1col-book");
    assert!(d.stories[0].blocks.iter().any(|b| b.role == Role::Table));
}

/// pm-import (text): a line in capitals is always one level below "Part" /
/// "Chapter" lines, and level 1 when there are none — even when the file uses
/// `===` and `---` underlines for levels 1 and 2, so a level-3 capitals
/// heading outranks them. text-00: "VOLUME AND LANGUAGE" (under a `---`
/// heading) becomes Heading(1).
#[test]
#[ignore]
fn capitals_headings_rank_below_underlined_ones() {
    let (s, d) = imported("text-00");
    assert!(s.truth.stories[0]
        .blocks
        .iter()
        .any(|b| b.role == Role::Heading(3) && b.text() == "Volume and Language"));
    let b = d.stories[0]
        .blocks
        .iter()
        .find(|b| b.text() == "VOLUME AND LANGUAGE")
        .expect("block");
    assert_eq!(b.role, Role::Heading(3));
}

/// pm-pdf: resource dictionaries (/Font, /XObject) are written in HashMap
/// order, so exporting the same layout twice gives different bytes
/// (no reproducible output; byte-level golden tests impossible).
#[test]
#[ignore]
fn pdf_export_is_deterministic() {
    let s = sample("pdf-04-a4-2col-report");
    let (book, _) = fonts();
    let r = lay_out(&s.truth);
    let opts = pm_pdf::PdfOptions::default();
    let a = pm_pdf::export_with(&r, book, &s.truth.assets, &opts);
    let b = pm_pdf::export_with(&r, book, &s.truth.assets, &opts);
    assert!(a == b, "two exports of one layout differ");
}

/// A one-page PDF with Helvetica text lines (uncompressed, valid xref).
fn tiny_pdf(lines: &[&str]) -> Vec<u8> {
    let mut content = String::from("BT /F1 10 Tf 12 TL 72 720 Td\n");
    for l in lines {
        content.push_str(&format!("({l}) Tj T*\n"));
    }
    content.push_str("ET");
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R \
         /Resources << /Font << /F1 5 0 R >> >> >>"
            .to_string(),
        format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_string(),
    ];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for off in offsets {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objs.len() + 1
        )
        .as_bytes(),
    );
    out
}

fn import_tiny(bytes: &[u8]) -> Result<Document, String> {
    pm_pdfin::import_pdf(
        bytes,
        "tiny.pdf",
        PageSetup::for_preset(&find_preset("A5").unwrap()),
        StyleSheet::book(Pt(10.0)),
    )
    .map(|i| i.doc)
    .map_err(|e| e.0)
}

/// pm-pdfin: de-hyphenation (`build.rs`, `hypher::hyphenate` on the joined
/// word, hypher built without `alloc`) panics when the two halves of a word
/// hyphenated at a line end add up to more than 45 bytes; the importer's panic
/// guard turns that into "the PDF could not be read (malformed file)", so the
/// whole document fails to import.
#[test]
#[ignore]
fn dehyphenation_survives_long_joined_words() {
    let ok = tiny_pdf(&[
        "The first line of a short paragraph ends with a hyphen-",
        "ated word and goes on.",
    ]);
    let d = import_tiny(&ok).expect("short word imports");
    assert!(texts(&d).join(" ").contains("hyphenated"));
    let long = tiny_pdf(&[
        "A paragraph that ends with a long chemical name pneumonoultramicro-",
        "scopicsilicovolcanoconiosisxyz and then carries on.",
    ]);
    let r = import_tiny(&long);
    assert!(r.is_ok(), "{:?}", r.err());
}
