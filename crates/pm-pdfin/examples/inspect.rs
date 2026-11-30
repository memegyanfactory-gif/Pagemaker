//! Import PDFs and print aggregate statistics (no document text), for checking the
//! importer against real files: `cargo run -p pm-pdfin --release --example inspect -- a.pdf b.pdf`.

use pm_model::doc::StyleSheet;
use pm_model::page::{find_preset, PageSetup};
use pm_model::units::Pt;

fn main() {
    for path in std::env::args().skip(1) {
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("{path}: {e}");
                continue;
            }
        };
        let t = std::time::Instant::now();
        let r = pm_pdfin::import_pdf(
            &bytes,
            &path,
            PageSetup::for_preset(&find_preset("A5").expect("A5")),
            StyleSheet::book(Pt(10.0)),
        );
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        match r {
            Ok(imp) => {
                let pages = pm_pdfin::extract(&bytes).map(|p| p.len()).unwrap_or(0);
                println!(
                    "{path}: {pages} pages, {:.0} ms, {} words, {} | {} flags, {} warnings, {} furniture lines, image-only pages {:?}",
                    ms,
                    imp.doc.word_count(),
                    imp.report.summary(),
                    imp.report.flags.len(),
                    imp.report.warnings.len(),
                    imp.doc.furniture.headers.len() + imp.doc.furniture.footers.len(),
                    imp.report.image_only_pages,
                );
            }
            Err(e) => println!("{path}: error after {ms:.0} ms: {e}"),
        }
    }
}
