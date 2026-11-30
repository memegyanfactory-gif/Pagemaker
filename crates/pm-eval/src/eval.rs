//! Running the importers over the corpus and summarising (TEST-02).

use std::collections::BTreeMap;
use std::fmt::Write as _;

use pm_model::doc::Document;
use pm_model::import::ImportError;

use crate::corpus::{import_setup, par_map, Format, Sample};
use crate::metrics::{compare, Counts, Metrics};

/// Import a corpus sample with the matching importer.
pub fn import(s: &Sample) -> Result<Document, ImportError> {
    let (setup, styles) = import_setup();
    let name = s.file_name();
    match s.format {
        Format::Pdf => pm_pdfin::import_pdf(&s.bytes, &name, setup, styles).map(|i| i.doc),
        Format::Markdown if !s.side_files.is_empty() => {
            // Images are read from disk relative to the file.
            let dir =
                std::env::temp_dir().join(format!("pm-eval-{}-{}", std::process::id(), s.name));
            for (path, bytes) in &s.side_files {
                let p = dir.join(path);
                if let Some(parent) = p.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let _ = std::fs::write(&p, bytes);
            }
            let r = pm_import::import_with_base(&s.bytes, &name, setup, styles, Some(&dir))
                .map(|i| i.doc);
            let _ = std::fs::remove_dir_all(&dir);
            r
        }
        _ => pm_import::import(&s.bytes, &name, setup, styles).map(|i| i.doc),
    }
}

/// Result of importing one sample.
#[derive(Debug, Clone)]
pub struct Evaluated {
    pub name: String,
    pub format: Format,
    pub pages: usize,
    pub metrics: Metrics,
    pub error: Option<String>,
    pub imported: Option<Document>,
}

pub fn evaluate(s: &Sample) -> Evaluated {
    match import(s) {
        Ok(doc) => Evaluated {
            name: s.name.clone(),
            format: s.format,
            pages: s.pages,
            metrics: compare(&s.truth, &doc, &s.furniture),
            error: None,
            imported: Some(doc),
        },
        Err(e) => Evaluated {
            name: s.name.clone(),
            format: s.format,
            pages: s.pages,
            metrics: Metrics::default(),
            error: Some(e.0),
            imported: None,
        },
    }
}

pub fn evaluate_all(samples: &[Sample]) -> Vec<Evaluated> {
    par_map(samples, evaluate)
}

/// Metrics summed per format (micro-averages).
#[derive(Debug, Clone, Default)]
pub struct Summary {
    pub docs: usize,
    pub errors: usize,
    pub metrics: Metrics,
}

pub fn summarise(results: &[Evaluated]) -> BTreeMap<Format, Summary> {
    let mut out: BTreeMap<Format, Summary> = BTreeMap::new();
    for r in results {
        let s = out.entry(r.format).or_default();
        s.docs += 1;
        if r.error.is_some() {
            s.errors += 1;
        }
        s.metrics.add(&r.metrics);
    }
    out
}

fn pct(v: Option<f64>) -> String {
    match v {
        Some(v) => format!("{:.3}", v),
        None => "n/a".into(),
    }
}

fn prf(c: &Counts) -> String {
    match (c.precision(), c.recall(), c.f1()) {
        (_, None, _) if c.got == 0 => "n/a".into(),
        (p, r, f) => format!("{} / {} / **{}**", pct(p), pct(r), pct(f)),
    }
}

/// The per-format summary table, as Markdown.
pub fn summary_table(sum: &BTreeMap<Format, Summary>) -> String {
    let mut s = String::new();
    s.push_str("| Format | Docs | Headings P / R / **F1** | Heading level acc. | List items P / R / **F1** | Item level acc. | Item ordered acc. | Tables P / R / **F1** | Table shape acc. | Figures F1 | Footnote links | Blocks matched | Reading order (Kendall τ dist. / adjacent errors) | Header/footer removal | **Text loss** (words lost / total) |\n");
    s.push_str("|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|\n");
    for (f, x) in sum {
        let m = &x.metrics;
        let errors = if x.errors > 0 {
            format!(" ({} failed)", x.errors)
        } else {
            String::new()
        };
        let _ = writeln!(
            s,
            "| {} | {}{} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} / {} | {} | **{}** ({} / {}) |",
            f.label(),
            x.docs,
            errors,
            prf(&m.headings),
            pct(m.heading_level_acc()),
            prf(&m.items),
            pct(m.item_level_acc()),
            pct(m.item_ordered_acc()),
            prf(&m.tables),
            pct(m.table_shape_acc()),
            pct(m.figures.f1()),
            pct(m.note_link_acc()),
            pct(m.match_rate()),
            pct(m.kendall()),
            m.order_errors,
            pct(m.furniture_removal()),
            match m.text_loss() {
                Some(v) => format!("{:.4}", v),
                None => "n/a".into(),
            },
            m.words_lost,
            m.words,
        );
    }
    s
}

/// One row per document.
pub fn detail_table(results: &[Evaluated]) -> String {
    let mut s = String::new();
    s.push_str("| Document | Pages | Heading F1 | List F1 | Table F1 | Figure F1 | Notes linked | Order errors | Furniture removal | Words lost | Lost (sample) |\n");
    s.push_str("|---|---|---|---|---|---|---|---|---|---|---|\n");
    for r in results {
        let m = &r.metrics;
        if let Some(e) = &r.error {
            let _ = writeln!(
                s,
                "| {} | | import failed: {} | | | | | | | | |",
                r.name,
                e.replace('|', "/")
            );
            continue;
        }
        let _ = writeln!(
            s,
            "| {} | {} | {} | {} | {} | {} | {}/{} | {} | {} | {}/{} | {} |",
            r.name,
            if r.pages > 0 {
                r.pages.to_string()
            } else {
                String::new()
            },
            pct(m.headings.f1()),
            pct(m.items.f1()),
            pct(m.tables.f1()),
            pct(m.figures.f1()),
            m.notes_linked,
            m.notes,
            m.order_errors,
            pct(m.furniture_removal()),
            m.words_lost,
            m.words,
            m.lost_examples.join(" "),
        );
    }
    s
}
