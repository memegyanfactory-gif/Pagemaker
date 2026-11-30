//! Side-by-side view of one corpus document, for chasing an importer error:
//! `cargo run -p pm-eval --release --example inspect -- pdf-03-69in-1col-book`
//! prints the ground-truth blocks and the imported blocks with roles and notes.
use pm_eval::corpus::{build, recipes};
use pm_eval::eval::import;
use pm_eval::metrics::compare;
use pm_model::doc::{Document, Role};

fn dump(title: &str, d: &Document) {
    println!(
        "==== {title}: {} blocks, {} notes",
        d.stories[0].blocks.len(),
        d.notes.len()
    );
    for (i, b) in d.stories[0].blocks.iter().enumerate() {
        let notes: Vec<String> = b
            .runs
            .iter()
            .filter_map(|r| r.note)
            .map(|n| format!("^{}", d.note_number(n).unwrap_or(0)))
            .collect();
        let mut t = b.text().replace('\n', " / ");
        if t.chars().count() > 110 && !std::env::args().any(|a| a == "--full") {
            t = t.chars().take(110).collect::<String>() + "…";
        }
        let role = match b.role {
            Role::Heading(l) => format!("H{l}"),
            Role::ListItem { level, ordered } => {
                format!("LI{level}{}", if ordered { "#" } else { "•" })
            }
            r => format!("{r:?}"),
        };
        println!("{i:4} {role:10} {t} {}", notes.join(" "));
    }
    for n in &d.notes {
        let t: String = n
            .blocks
            .iter()
            .map(|b| b.text())
            .collect::<Vec<_>>()
            .join(" ");
        println!(
            "     note {:?} (#{:?}): {}",
            n.id,
            d.note_number(n.id),
            t.chars().take(100).collect::<String>()
        );
    }
    if !d.furniture.headers.is_empty() || !d.furniture.footers.is_empty() {
        println!("     furniture: {:?}", d.furniture);
    }
}

fn main() {
    let name = std::env::args().nth(1).expect("document name");
    let r = recipes()
        .into_iter()
        .find(|r| r.name == name)
        .expect("no such corpus document");
    let s = build(&r);
    dump("truth", &s.truth);
    match import(&s) {
        Ok(d) => {
            dump("imported", &d);
            let m = compare(&s.truth, &d, &s.furniture);
            println!("{m:#?}");
        }
        Err(e) => println!("import failed: {e}"),
    }
    if std::env::args().any(|a| a == "--blocks") {
        // The PDF importer's per-page view: geometry and role hints.
        for p in pm_pdfin::extract(&s.bytes).unwrap_or_default() {
            println!("---- page {} ({} × {})", p.number, p.width, p.height);
            for b in &p.blocks {
                let t: String = b.text.replace('\n', " / ").chars().take(90).collect();
                println!(
                    "  {:?} col {:?} [{:.0} {:.0} {:.0} {:.0}] {:.1}pt{}: {t}",
                    b.kind,
                    b.column,
                    b.bbox[0],
                    b.bbox[1],
                    b.bbox[2],
                    b.bbox[3],
                    b.font_size,
                    if b.bold { " bold" } else { "" }
                );
            }
        }
    }
    if std::env::args().any(|a| a == "--save") {
        let p = std::env::temp_dir().join(s.file_name());
        std::fs::write(&p, &s.bytes).expect("save");
        println!("saved {}", p.display());
    }
}
