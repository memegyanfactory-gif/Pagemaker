//! Performance budgets (TEST-07): `cargo run -p pm-eval --release --example perf`.
use pm_eval::perf::{book, time_layout, time_open_docx, CHAPTERS_100, CHAPTERS_300};

fn main() {
    for (label, chapters) in [("~100 pages", CHAPTERS_100), ("~300 pages", CHAPTERS_300)] {
        let doc = book(chapters, "6 × 9 in");
        // Best of three, so a busy machine does not skew the numbers.
        let mut best = time_layout(&doc);
        for _ in 0..2 {
            let t = time_layout(&doc);
            if t.resize < best.resize {
                best.resize = t.resize;
            }
            if t.cold < best.cold {
                best.cold = t.cold;
            }
            if t.warm < best.warm {
                best.warm = t.warm;
            }
        }
        println!(
            "{label}: {} pages 6×9 — cold layout {:?}, warm re-layout {:?}, re-flow to A5 ({} pages) {:?}",
            best.pages, best.cold, best.warm, best.resize_pages, best.resize
        );
        let (import, lay, pages) = time_open_docx(&doc);
        println!(
            "{label}: open as DOCX — import {import:?} + layout {lay:?} = {:?} ({pages} pages)",
            import + lay
        );
    }
}
