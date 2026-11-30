//! TEST-07 performance budgets. Release builds only (`cargo test -p pm-eval
//! --release --test perf`); debug timings mean nothing. Numbers are printed by
//! `cargo run -p pm-eval --release --example perf`.
#![cfg(not(debug_assertions))]

use std::time::Duration;

use pm_eval::perf::{book, time_layout, CHAPTERS_100, CHAPTERS_300};

/// Best of three runs, so a busy CI machine does not fail the budget by chance.
fn best(doc: &pm_model::doc::Document) -> pm_eval::perf::Timings {
    let mut b = time_layout(doc);
    for _ in 0..2 {
        let t = time_layout(doc);
        b.cold = b.cold.min(t.cold);
        b.warm = b.warm.min(t.warm);
        b.resize = b.resize.min(t.resize);
    }
    b
}

#[test]
fn reflow_of_100_pages_is_under_200_ms() {
    let t = best(&book(CHAPTERS_100, "6 × 9 in"));
    println!("{t:?}");
    assert!(t.pages >= 100, "only {} pages", t.pages);
    assert!(
        t.resize < Duration::from_millis(200),
        "re-flow took {:?}",
        t.resize
    );
    assert!(
        t.warm < Duration::from_millis(200),
        "re-layout took {:?}",
        t.warm
    );
}

#[test]
fn layout_of_300_pages_is_under_3_s() {
    let t = best(&book(CHAPTERS_300, "6 × 9 in"));
    println!("{t:?}");
    assert!(t.pages >= 300, "only {} pages", t.pages);
    assert!(
        t.cold < Duration::from_secs(3),
        "cold layout took {:?}",
        t.cold
    );
}
