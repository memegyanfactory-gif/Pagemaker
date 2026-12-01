//! TEST-01 / TEST-02 / TEST-06 in CI: the generated corpus is complete and
//! deterministic, every importer stays at or above the quality floors measured
//! when the baseline (`docs/eval.md`) was written, and every imported document
//! lays out cleanly at eight page sizes.
//!
//! Floors sit about 0.05 below the measured values, so noise-free regressions
//! fail and improvements pass. Raise them when an importer gets better.

use std::sync::OnceLock;

use pm_eval::corpus::{corpus, recipes, Format, Sample};
use pm_eval::eval::{evaluate_all, summarise, summary_table, Evaluated};
use pm_eval::matrix::{self, ProblemKind};
use pm_model::doc::Document;

fn data() -> &'static (Vec<Sample>, Vec<Evaluated>) {
    static D: OnceLock<(Vec<Sample>, Vec<Evaluated>)> = OnceLock::new();
    D.get_or_init(|| {
        let s = corpus();
        let e = evaluate_all(&s);
        (s, e)
    })
}

#[test]
fn corpus_has_the_planned_documents() {
    let (samples, _) = data();
    let n = |f: Format| samples.iter().filter(|s| s.format == f).count();
    assert!(n(Format::Docx) >= 10 && n(Format::DocxHand) >= 10);
    assert!(n(Format::Docx) + n(Format::DocxHand) >= 20);
    assert!(n(Format::Pdf) >= 30);
    assert!(n(Format::Markdown) + n(Format::Text) >= 10);
    // PDFs cover 1–3 columns and several sizes, and have furniture.
    let pdfs: Vec<&Sample> = samples.iter().filter(|s| s.format == Format::Pdf).collect();
    for cols in 1..=3 {
        assert!(pdfs.iter().any(|s| s.truth.setup.columns == cols));
    }
    assert!(pdfs.iter().all(|s| s.pages >= 2 && !s.furniture.is_empty()));
    // The truth has every structure somewhere.
    use pm_model::doc::Role;
    let roles: Vec<Role> = samples
        .iter()
        .flat_map(|s| s.truth.stories[0].blocks.iter().map(|b| b.role))
        .collect();
    for l in 1..=4 {
        assert!(roles.contains(&Role::Heading(l)), "heading {l}");
    }
    for want in [Role::Table, Role::Figure, Role::Code, Role::BlockQuote] {
        assert!(roles.contains(&want), "{want:?}");
    }
    assert!(roles
        .iter()
        .any(|r| matches!(r, Role::ListItem { level: 3, .. })));
    assert!(samples.iter().any(|s| !s.truth.notes.is_empty()));
}

#[test]
fn corpus_is_deterministic() {
    let r = recipes();
    for name in [
        "docx-styled-03",
        "docx-hand-04",
        "markdown-02",
        "text-01",
        "pdf-04-a4-2col-report",
    ] {
        let rec = r.iter().find(|x| x.name == name).expect("recipe");
        let a = pm_eval::corpus::build(rec);
        let b = pm_eval::corpus::build(rec);
        assert_eq!(
            a.truth, b.truth,
            "{name}: ground truth differs between builds"
        );
        assert_eq!(a.furniture, b.furniture, "{name}");
        // PDF bytes are not compared: pm-pdf writes resource dictionaries in
        // HashMap order, so two exports of one layout differ (known_bugs.rs).
        if a.format != Format::Pdf {
            assert_eq!(a.bytes, b.bytes, "{name} differs between builds");
        }
    }
}

/// Minimum per-format values. `None` = not measured for that format.
struct Floor {
    format: Format,
    heading_f1: f64,
    heading_level: f64,
    item_f1: f64,
    item_level: f64,
    item_ordered: f64,
    table_f1: Option<f64>,
    table_shape: Option<f64>,
    figure_f1: Option<f64>,
    note_links: Option<f64>,
    matched: f64,
    /// Maximum normalised Kendall τ distance.
    max_kendall: f64,
    furniture: Option<f64>,
    /// Maximum share of words lost (0 = none may be lost).
    max_text_loss: f64,
}

/// Measured 2026-11-30 (see docs/eval.md) minus about 0.05.
const FLOORS: [Floor; 5] = [
    Floor {
        format: Format::Docx,
        heading_f1: 0.95,
        heading_level: 0.95,
        item_f1: 0.95,
        item_level: 0.95,
        item_ordered: 0.95,
        table_f1: Some(0.95),
        table_shape: Some(0.95),
        figure_f1: Some(0.95),
        note_links: Some(0.95),
        matched: 0.95,
        max_kendall: 0.01,
        furniture: None,
        max_text_loss: 0.0,
    },
    Floor {
        format: Format::DocxHand,
        heading_f1: 0.95,
        // Measured 0.879: a bold heading at body size reads as level 3, not 4.
        heading_level: 0.82,
        item_f1: 0.95,
        item_level: 0.95,
        item_ordered: 0.95,
        table_f1: Some(0.95),
        table_shape: Some(0.95),
        figure_f1: Some(0.95),
        note_links: Some(0.95),
        matched: 0.95,
        max_kendall: 0.01,
        furniture: None,
        max_text_loss: 0.0,
    },
    Floor {
        format: Format::Markdown,
        heading_f1: 0.95,
        heading_level: 0.95,
        item_f1: 0.95,
        item_level: 0.95,
        item_ordered: 0.95,
        table_f1: Some(0.95),
        table_shape: Some(0.95),
        figure_f1: Some(0.95),
        note_links: Some(0.95),
        matched: 0.95,
        max_kendall: 0.01,
        furniture: None,
        max_text_loss: 0.0,
    },
    Floor {
        format: Format::Text,
        heading_f1: 0.95,
        // Measured 0.707: a capitals line becomes level 1 even below `===`/`---` headings.
        heading_level: 0.65,
        item_f1: 0.95,
        item_level: 0.95,
        item_ordered: 0.95,
        table_f1: None,
        table_shape: None,
        figure_f1: None,
        note_links: None,
        matched: 0.95,
        max_kendall: 0.01,
        furniture: None,
        max_text_loss: 0.0,
    },
    Floor {
        format: Format::Pdf,
        // Measured 2026-12-01 (after the importer fixes) minus about 0.03.
        // Heading F1 1.000, levels 1.000.
        heading_f1: 0.97,
        heading_level: 0.97,
        // Measured 0.999 / 0.990 / 1.000.
        item_f1: 0.96,
        item_level: 0.96,
        item_ordered: 0.97,
        // Measured 0.965 (ruled tables); shape 0.927.
        table_f1: Some(0.93),
        table_shape: Some(0.89),
        figure_f1: Some(0.97),
        // Measured 0.994.
        note_links: Some(0.96),
        // Measured 0.999.
        matched: 0.97,
        // Measured 0.000.
        max_kendall: 0.01,
        // Measured 0.993.
        furniture: Some(0.96),
        // Measured 0.00004 (3 of 71 549 words).
        max_text_loss: 0.0005,
    },
];

#[test]
fn import_quality_meets_floors() {
    let (_, results) = data();
    let sum = summarise(results);
    let table = summary_table(&sum);
    println!("{table}");
    let mut fails: Vec<String> = Vec::new();
    for r in results {
        if let Some(e) = &r.error {
            fails.push(format!("{}: import failed: {e}", r.name));
        }
    }
    for f in &FLOORS {
        let Some(s) = sum.get(&f.format) else {
            fails.push(format!("{:?}: no documents", f.format));
            continue;
        };
        let m = &s.metrics;
        let label = f.format.label();
        let mut at_least = |what: &str, v: Option<f64>, floor: Option<f64>| {
            if let Some(floor) = floor {
                match v {
                    Some(v) if v + 1e-9 >= floor => {}
                    v => fails.push(format!("{label}: {what} {v:?} < floor {floor}")),
                }
            }
        };
        at_least("heading F1", m.headings.f1(), Some(f.heading_f1));
        at_least(
            "heading level",
            m.heading_level_acc(),
            Some(f.heading_level),
        );
        at_least("list-item F1", m.items.f1(), Some(f.item_f1));
        at_least("item level", m.item_level_acc(), Some(f.item_level));
        at_least("item ordered", m.item_ordered_acc(), Some(f.item_ordered));
        at_least("table F1", m.tables.f1(), f.table_f1);
        at_least("table shape", m.table_shape_acc(), f.table_shape);
        at_least("figure F1", m.figures.f1(), f.figure_f1);
        at_least("footnote links", m.note_link_acc(), f.note_links);
        at_least("blocks matched", m.match_rate(), Some(f.matched));
        at_least("furniture removal", m.furniture_removal(), f.furniture);
        let k = m.kendall().unwrap_or(0.0);
        if k > f.max_kendall {
            fails.push(format!("{label}: Kendall distance {k} > {}", f.max_kendall));
        }
        let loss = m.text_loss().unwrap_or(0.0);
        if loss > f.max_text_loss {
            fails.push(format!(
                "{label}: text loss {loss} ({} of {} words, e.g. {:?}) > {}",
                m.words_lost, m.words, m.lost_examples, f.max_text_loss
            ));
        }
    }
    assert!(fails.is_empty(), "{}\n\n{table}", fails.join("\n"));
}

/// An all-letter word longer than 45 bytes makes `pm-text` hyphenation panic
/// (hypher without `alloc`); see `known_bugs.rs`. The PDF importer can produce
/// such a word by interleaving two lines, so those documents are skipped here
/// until both bugs are fixed — and the skip is counted so it cannot grow.
fn has_overlong_word(doc: &Document) -> bool {
    pm_eval::metrics::body_text(doc)
        .split(|c: char| !c.is_alphabetic())
        .any(|w| w.len() > 45)
}

#[test]
fn page_size_matrix_is_clean() {
    let (samples, results) = data();
    let mut skipped = Vec::new();
    let docs: Vec<(String, Document)> = results
        .iter()
        .zip(samples.iter())
        .filter_map(|(e, s)| {
            let d = e.imported.clone().unwrap_or_else(|| s.truth.clone());
            if has_overlong_word(&d) {
                skipped.push(e.name.clone());
                return None;
            }
            Some((e.name.clone(), d))
        })
        .collect();
    assert!(
        skipped.len() <= 1,
        "documents with overlong words: {skipped:?}"
    );
    let rep = matrix::run(&docs);
    println!("{}", rep.summary());
    assert_eq!(rep.layouts, docs.len() * 8);
    for k in [
        ProblemKind::Overset,
        ProblemKind::OffPage,
        ProblemKind::Overlap,
        ProblemKind::OutsideFrames,
        ProblemKind::LostText,
        ProblemKind::Panic,
    ] {
        assert_eq!(rep.count(k), 0, "{k:?}\n{}", rep.summary());
    }
}
