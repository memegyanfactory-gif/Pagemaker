//! The evaluation corpus (TEST-01): ground-truth documents generated from fixed
//! seeds and written in every source format. Nothing third-party is shipped;
//! the same corpus is rebuilt bit for bit on every run.

use pm_model::doc::{Document, StyleSheet};
use pm_model::page::{find_preset, PageSetup};
use pm_model::templates;
use pm_model::Pt;

use crate::emit::{docx, markdown, pdf, text};
use crate::truth::{generate, Features, Spec};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Format {
    /// Word with real heading, list, caption, quote and code styles.
    Docx,
    /// Word formatted by hand: bold/large headings, typed list markers.
    DocxHand,
    Markdown,
    Text,
    /// Born-digital PDF from our own layout engine (folios, running heads).
    Pdf,
}

impl Format {
    pub const ALL: [Format; 5] = [
        Format::Docx,
        Format::DocxHand,
        Format::Markdown,
        Format::Text,
        Format::Pdf,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Format::Docx => "DOCX (styled)",
            Format::DocxHand => "DOCX (hand-formatted)",
            Format::Markdown => "Markdown",
            Format::Text => "Plain text",
            Format::Pdf => "PDF",
        }
    }

    pub fn ext(self) -> &'static str {
        match self {
            Format::Docx | Format::DocxHand => "docx",
            Format::Markdown => "md",
            Format::Text => "txt",
            Format::Pdf => "pdf",
        }
    }
}

/// How a corpus document is generated.
#[derive(Debug, Clone, PartialEq)]
pub struct Recipe {
    pub name: String,
    pub format: Format,
    pub spec: Spec,
    /// PDF only: page preset, columns and template.
    pub preset: &'static str,
    pub columns: u32,
    pub template: &'static str,
}

/// One corpus document: the source file and its ground truth.
#[derive(Debug, Clone)]
pub struct Sample {
    pub name: String,
    pub format: Format,
    pub bytes: Vec<u8>,
    /// Files next to the source (images referenced by Markdown).
    pub side_files: Vec<(String, Vec<u8>)>,
    pub truth: Document,
    /// Running heads and folios printed on the pages (PDF only).
    pub furniture: Vec<String>,
    /// Pages in the source (PDF only).
    pub pages: usize,
    pub recipe: Recipe,
}

impl Sample {
    pub fn file_name(&self) -> String {
        format!("{}.{}", self.name, self.format.ext())
    }
}

const PDF_PAGES: [(&str, u32); 10] = [
    ("A4", 1),
    ("A5", 1),
    ("Letter", 1),
    ("6 × 9 in", 1),
    ("A4", 2),
    ("Letter", 2),
    ("A4", 3),
    ("5 × 8 in", 1),
    ("A3", 3),
    ("Letter", 3),
];
const PDF_TEMPLATES: [&str; 3] = ["Book", "Report", "Academic"];

/// The recipes of the whole corpus: 10 styled DOCX, 10 hand-formatted DOCX,
/// 6 Markdown, 6 plain text, 30 PDF.
pub fn recipes() -> Vec<Recipe> {
    let mut out = Vec::new();
    let mut add = |name: String, format: Format, spec: Spec| {
        out.push(Recipe {
            name,
            format,
            spec,
            preset: "A5",
            columns: 1,
            template: "Book",
        })
    };
    for i in 0..10u64 {
        let mut s = Spec::new(1000 + i, Features::all());
        s.sections = (2, 2 + (i as usize % 2));
        add(format!("docx-styled-{i:02}"), Format::Docx, s);
    }
    for i in 0..10u64 {
        let mut s = Spec::new(2000 + i, Features::all());
        s.sections = (2, 2 + (i as usize % 2));
        add(format!("docx-hand-{i:02}"), Format::DocxHand, s);
    }
    for i in 0..6u64 {
        add(
            format!("markdown-{i:02}"),
            Format::Markdown,
            Spec::new(3000 + i, Features::all()),
        );
    }
    for i in 0..6u64 {
        add(
            format!("text-{i:02}"),
            Format::Text,
            Spec::new(4000 + i, Features::plain_text()),
        );
    }
    for i in 0..30usize {
        let (preset, columns) = PDF_PAGES[i % PDF_PAGES.len()];
        let template = PDF_TEMPLATES[i % PDF_TEMPLATES.len()];
        let mut f = Features::all();
        // A third of the PDFs are text-led (footnotes, lists, no tables or pictures).
        if i % 3 == 2 {
            f.tables = false;
            f.figures = false;
        }
        let spec = Spec::new(5000 + i as u64, f);
        let slug: String = preset
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect::<String>()
            .to_lowercase();
        out.push(Recipe {
            name: format!("pdf-{i:02}-{slug}-{columns}col-{}", template.to_lowercase()),
            format: Format::Pdf,
            spec,
            preset,
            columns,
            template,
        });
    }
    out
}

/// Page setup and styles for a PDF recipe: the template at that size, with the
/// body size recomputed for the column measure.
pub fn pdf_setup(preset: &str, columns: u32, template: &str) -> (PageSetup, StyleSheet) {
    let base = PageSetup::for_preset(&find_preset(preset).expect("preset exists"));
    let mut s = templates::setup_for(template, &base);
    s.columns = columns;
    let m = s.margins;
    let w = s.size.width.0 - m.left.0 - m.right.0;
    let n = columns.max(1) as f64;
    let measure = (w - s.gutter.0 * (n - 1.0)) / n;
    let chars = if columns > 1 { 50.0 } else { 64.0 };
    let size = templates::body_size_for(Pt(measure), chars);
    (s, templates::stylesheet(template, size))
}

/// Default page setup the importers are given (the user's choice in the app).
pub fn import_setup() -> (PageSetup, StyleSheet) {
    (
        PageSetup::for_preset(&find_preset("A5").expect("A5")),
        StyleSheet::book(Pt(10.0)),
    )
}

/// Build one corpus document from its recipe.
pub fn build(r: &Recipe) -> Sample {
    let (setup, styles) = if r.format == Format::Pdf {
        pdf_setup(r.preset, r.columns, r.template)
    } else {
        import_setup()
    };
    let truth = generate(&r.spec, setup, styles);
    let mut sample = Sample {
        name: r.name.clone(),
        format: r.format,
        bytes: Vec::new(),
        side_files: Vec::new(),
        truth,
        furniture: Vec::new(),
        pages: 0,
        recipe: r.clone(),
    };
    match r.format {
        Format::Docx => sample.bytes = docx::emit(&sample.truth, docx::Flavour::Clean),
        Format::DocxHand => sample.bytes = docx::emit(&sample.truth, docx::Flavour::Hand),
        Format::Markdown => {
            let (md, files) = markdown::emit(&sample.truth, &format!("{}-images", r.name));
            sample.bytes = md.into_bytes();
            sample.side_files = files;
        }
        Format::Text => sample.bytes = text::emit(&sample.truth).into_bytes(),
        Format::Pdf => {
            let out = pdf::emit(&sample.truth);
            sample.bytes = out.bytes;
            sample.furniture = out.furniture;
            sample.pages = out.pages;
        }
    }
    sample
}

/// Run `f` over `items` on all cores, keeping the order of the results.
pub fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 32);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut results: Vec<Option<R>> = (0..items.len()).map(|_| None).collect();
    let slots = std::sync::Mutex::new(&mut results);
    std::thread::scope(|s| {
        for _ in 0..threads.min(items.len().max(1)) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if i >= items.len() {
                    break;
                }
                let r = f(&items[i]);
                slots.lock().expect("results lock")[i] = Some(r);
            });
        }
    });
    results
        .into_iter()
        .map(|r| r.expect("every item processed"))
        .collect()
}

/// The whole corpus, built in parallel.
pub fn corpus() -> Vec<Sample> {
    par_map(&recipes(), build)
}

/// Write the corpus (sources, side files and ground truth as Markdown) to `dir`.
pub fn write_to(dir: &std::path::Path, samples: &[Sample]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for s in samples {
        std::fs::write(dir.join(s.file_name()), &s.bytes)?;
        for (path, bytes) in &s.side_files {
            let p = dir.join(path);
            if let Some(parent) = p.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(p, bytes)?;
        }
        let (truth_md, _) = markdown::emit(&s.truth, &format!("{}-images", s.name));
        std::fs::write(dir.join(format!("{}.truth.md", s.name)), truth_md)?;
    }
    Ok(())
}
