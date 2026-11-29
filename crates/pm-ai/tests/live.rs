//! Live API smoke test. Ignored by default; run with
//! `ANTHROPIC_API_KEY=… cargo test -p pm-ai --test live -- --ignored`.

use pm_ai::semantic::SemanticOptions;
use pm_ai::*;
use pm_model::doc::{Document, StyleSheet};
use pm_model::import::ImportReport;
use pm_model::page::{find_preset, PageSetup};
use pm_model::units::Pt;

#[test]
#[ignore = "needs ANTHROPIC_API_KEY and network"]
fn live_semantic_pass() {
    let Ok(key) = std::env::var("ANTHROPIC_API_KEY") else {
        return;
    };
    let cfg = AiConfig {
        api_key: Some(ApiKey::new(key)),
        monthly_cap_usd: Some(0.50),
        ..AiConfig::default()
    };
    let provider = connect(&cfg, Spend::default()).unwrap();
    let doc = Document::from_simple_markdown(
        PageSetup::for_preset(&find_preset("A5").unwrap()),
        StyleSheet::book(Pt(10.0)),
        "Chapter 1\n\nIt was a dark and stormy night.\n\n1.1 The storm\n\nRain fell.",
    );
    let mut report = ImportReport::default();
    report.count(&doc);
    let r = run_semantic_pass(
        &provider,
        &cfg,
        &doc,
        &report,
        &SemanticOptions::default(),
        &|_| true,
    )
    .unwrap();
    let mut d = doc.clone();
    r.command.apply(&mut d).unwrap();
    assert_eq!(d.word_count(), doc.word_count(), "no text lost or invented");
    assert!(provider.spend().usd > 0.0);
}
