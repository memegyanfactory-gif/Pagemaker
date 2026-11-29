//! Import files and print what came out, for manual checks against real documents:
//! `cargo run -p pm-import --release --example import_report -- <file>...`

use std::time::Instant;

use pm_model::doc::StyleSheet;
use pm_model::page::{find_preset, PageSetup};
use pm_model::Pt;

fn main() {
    let setup = PageSetup::for_preset(&find_preset("A5").expect("A5 preset"));
    for path in std::env::args().skip(1) {
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                eprintln!("{path}: {e}");
                continue;
            }
        };
        let dir = std::path::Path::new(&path).parent();
        let t = Instant::now();
        let r = pm_import::import_with_base(
            &bytes,
            &path,
            setup.clone(),
            StyleSheet::book(Pt(10.0)),
            dir,
        );
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        match r {
            Ok(imp) => {
                println!(
                    "{path}: {:?} in {ms:.1} ms — \"{}\"",
                    imp.kind, imp.doc.meta.title
                );
                println!("  {}", imp.report.summary());
                println!(
                    "  {} words, {} flags, furniture {:?}",
                    imp.doc.word_count(),
                    imp.report.flags.len(),
                    imp.doc.furniture
                );
                for w in &imp.report.warnings {
                    println!("  warning: {w}");
                }
                for b in imp.doc.stories[0].blocks.iter().take(40) {
                    let text: String = b.text().chars().take(70).collect();
                    println!("  [{}] {text}", b.role.label());
                }
            }
            Err(e) => println!("{path}: error: {e}"),
        }
    }
}
