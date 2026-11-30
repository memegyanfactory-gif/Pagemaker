//! TEST-08: random mutations of generated DOCX, PDF, Markdown and text files
//! never panic an importer. Bounded so the suite stays fast; set
//! `PM_FUZZ_ITERS` (per format, default 240) for a longer run.

use pm_eval::corpus::{build, par_map, recipes, Format, Sample};
use pm_eval::emit::docx;
use pm_eval::fuzz::{import_any, mutate, mutate_docx, tokens_for, Outcome};
use pm_eval::rng::Rng;

/// The files of a DOCX package.
type Parts = Vec<(String, Vec<u8>)>;

fn iters() -> usize {
    std::env::var("PM_FUZZ_ITERS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(240)
}

/// A few small documents of each format (one chapter keeps PDFs short).
fn seeds() -> Vec<Sample> {
    let wanted = [
        "docx-styled-00",
        "docx-styled-06",
        "docx-hand-01",
        "markdown-01",
        "text-02",
        "pdf-01-a5-1col-report",
        "pdf-04-a4-2col-report",
        "pdf-06-a4-3col-book",
    ];
    let rs: Vec<_> = recipes()
        .into_iter()
        .filter(|r| wanted.contains(&r.name.as_str()))
        .map(|mut r| {
            r.spec.chapters = 1;
            r
        })
        .collect();
    par_map(&rs, build)
}

#[derive(Debug, Clone, Copy)]
enum Mode {
    /// Raw bytes of the file.
    Bytes,
    /// One XML part of a DOCX, re-zipped.
    DocxXml,
}

#[test]
fn mutated_files_never_panic_an_importer() {
    let samples = seeds();
    let n = iters();
    let mut jobs: Vec<(Format, Mode, usize)> = Vec::new();
    for f in [Format::Docx, Format::Markdown, Format::Text, Format::Pdf] {
        for i in 0..n {
            jobs.push((f, Mode::Bytes, i));
        }
    }
    for i in 0..n {
        jobs.push((Format::Docx, Mode::DocxXml, i));
    }
    let parts: Vec<(String, Parts)> = samples
        .iter()
        .filter(|s| matches!(s.format, Format::Docx | Format::DocxHand))
        .map(|s| (s.name.clone(), docx::parts(&s.bytes)))
        .collect();
    let results: Vec<(String, Outcome)> = par_map(&jobs, |&(f, mode, i)| {
        let mut r = Rng::new(0xF0F0 ^ ((f as u64) << 32) ^ ((mode as u64) << 40) ^ i as u64);
        let pool: Vec<&Sample> = samples
            .iter()
            .filter(|s| match f {
                Format::Docx => matches!(s.format, Format::Docx | Format::DocxHand),
                other => s.format == other,
            })
            .collect();
        let s = pool[r.below(pool.len())];
        let bytes = match mode {
            Mode::Bytes => mutate(&mut r, &s.bytes, tokens_for(f)),
            Mode::DocxXml => {
                let p = &parts[r.below(parts.len())].1;
                mutate_docx(&mut r, p)
            }
        };
        let label = format!("{:?}/{:?}#{i} from {}", f, mode, s.name);
        (label, import_any(&bytes, s.format))
    });
    let escaped: Vec<&(String, Outcome)> = results.iter().filter(|(_, o)| !o.returned).collect();
    let caught: Vec<&(String, Outcome)> = results
        .iter()
        .filter(|(_, o)| o.returned && o.panics > 0)
        .collect();
    let ok = results.iter().filter(|(_, o)| o.ok).count();
    println!(
        "{} mutated files: {} imported, {} rejected with an error, {} panics caught inside an importer, {} escaped",
        results.len(),
        ok,
        results.len() - ok - escaped.len(),
        caught.len(),
        escaped.len()
    );
    for (l, o) in caught.iter().take(5) {
        println!("  caught: {l}: {}", o.last_panic);
    }
    assert!(
        escaped.is_empty(),
        "importer panics escaped:\n{}",
        escaped
            .iter()
            .take(10)
            .map(|(l, o)| format!("{l}: {}", o.last_panic))
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert!(
        caught.is_empty(),
        "panics inside the PDF importer (turned into errors by its guard):\n{}",
        caught
            .iter()
            .take(10)
            .map(|(l, o)| format!("{l}: {}", o.last_panic))
            .collect::<Vec<_>>()
            .join("\n")
    );
    // The mutations must not be so destructive that nothing parses.
    assert!(
        ok * 5 >= results.len(),
        "only {ok} of {} parsed",
        results.len()
    );
}
