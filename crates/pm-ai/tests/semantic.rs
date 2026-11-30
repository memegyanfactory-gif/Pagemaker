//! Semantic pass tests — all offline with the mock provider.

use std::collections::HashMap;

use pm_ai::semantic::{describe_with_budget, validate, SemanticOptions};
use pm_ai::*;
use pm_model::doc::{AssetId, Block, BlockId, Document, Figure, Provenance, Role, Run, StyleSheet};
use pm_model::edit::Command;
use pm_model::import::{Flag, ImportReport};
use pm_model::page::{find_preset, PageSetup};
use pm_model::units::Pt;
use serde_json::{json, Value};

fn block(d: &mut Document, page: u32, role: Role, text: &str) -> BlockId {
    let s = d.stories[0].id;
    let mut b = Block::new(BlockId(0), role, vec![Run::plain(text)]);
    b.prov = Some(Provenance {
        page: Some(page),
        bbox: Some([72.0, 72.0, 400.0, 14.0]),
        confidence: Some(0.7),
        labelled_by: Some("rules".into()),
        source_style: Some("Minion 10pt".into()),
    });
    d.push(s, b)
}

/// b1..b9 as described in the module docs of the test.
fn sample() -> (Document, ImportReport) {
    let mut d = Document::new(
        PageSetup::for_preset(&find_preset("A5").unwrap()),
        StyleSheet::book(Pt(10.0)),
    );
    d.add_story(); // id 1
    block(&mut d, 1, Role::Paragraph, "The Journal — Spring"); // 2
    block(&mut d, 1, Role::Paragraph, "Introduction"); // 3
    block(
        &mut d,
        1,
        Role::Paragraph,
        "This paragraph starts on page one and",
    ); // 4
    block(&mut d, 2, Role::Paragraph, "The Journal — Spring"); // 5
    block(&mut d, 2, Role::Paragraph, "continues on page two."); // 6
    let s = d.stories[0].id;
    let mut fig = Block::new(BlockId(0), Role::Figure, vec![]);
    fig.figure = Some(Figure {
        asset: AssetId(999),
        alt: "chart".into(),
        width: 1.0,
    });
    fig.prov = Some(Provenance {
        page: Some(2),
        ..Provenance::default()
    });
    d.push(s, fig); // 7
    block(&mut d, 2, Role::Paragraph, "Figure 1. A chart."); // 8
    block(&mut d, 3, Role::Paragraph, "Right column text."); // 9
    block(&mut d, 3, Role::Paragraph, "Left column text."); // 10
    let mut report = ImportReport::default();
    report.flags.push(Flag {
        block: BlockId(3),
        reason: "bold one-line paragraph looks like a heading".into(),
    });
    report.count(&d);
    (d, report)
}

fn label(id: u64, role: &str, level: Option<u8>, conf: f64) -> Value {
    json!({"id": id, "role": role, "level": level, "ordered": null, "caption_for": null, "confidence": conf})
}

fn good_answer() -> String {
    let mut cap = label(8, "caption", None, 0.9);
    cap["caption_for"] = json!(7);
    json!({
        "blocks": [
            label(2, "paragraph", None, 0.9),
            label(3, "heading", Some(1), 0.95),
            label(4, "paragraph", None, 0.9),
            label(5, "paragraph", None, 0.9),
            label(6, "paragraph", None, 0.9),
            label(7, "figure", None, 0.99),
            cap,
            label(9, "paragraph", None, 0.5),
            label(10, "paragraph", None, 0.9),
        ],
        "reading_order": [{"page": 3, "ids": [10, 9]}],
        "merge_with_next": [4],
        "drop_as_furniture": [2, 5]
    })
    .to_string()
}

fn ok(text: String) -> Result<Response, AiError> {
    Ok(Response::text_only(FAST_MODEL, text))
}

fn yes(_: Progress) -> bool {
    true
}

fn texts(d: &Document) -> Vec<(Role, String)> {
    d.stories[0]
        .blocks
        .iter()
        .map(|b| (b.role, b.text()))
        .collect()
}

#[test]
fn full_pass_builds_one_undoable_batch() {
    let (doc, report) = sample();
    let mock = MockProvider::new(vec![ok(good_answer())]);
    let cfg = AiConfig::default();
    let r = run_semantic_pass(
        &mock,
        &cfg,
        &doc,
        &report,
        &SemanticOptions::default(),
        &yes,
    )
    .unwrap();
    assert_eq!(mock.calls(), 1);
    let req = &mock.requests()[0];
    assert_eq!(req.model, FAST_MODEL);
    assert!(req.json_schema.is_some());
    assert!(req.cache_system);
    // The description carries ids, previews, fonts and flags — and no full texts beyond previews.
    let sent = req.messages[0].content[0]["text"].as_str().unwrap();
    assert!(sent.contains("[3]") && sent.contains("FLAG=") && sent.contains("Minion 10pt"));

    let s = &r.summary;
    assert_eq!(s.roles_changed, 2, "{:?}", s.changes); // heading + caption
    assert_eq!(s.furniture_dropped.len(), 2);
    assert_eq!(s.merged, 1);
    assert_eq!(s.captions_linked, 1);
    assert_eq!(s.pages_reordered, 1);
    assert_eq!(s.low_confidence, vec![BlockId(9)]);
    assert!(s.usd > 0.0);
    assert!(matches!(r.command, Command::Batch(ref c) if !c.is_empty()));

    let mut d = doc.clone();
    let inverse = r.command.clone().apply(&mut d).unwrap();
    assert_eq!(
        texts(&d),
        vec![
            (Role::Heading(1), "Introduction".into()),
            (
                Role::Paragraph,
                "This paragraph starts on page one and continues on page two.".into()
            ),
            (Role::Figure, "Figure 1. A chart.".into()),
            (Role::Paragraph, "Left column text.".into()),
            (Role::Paragraph, "Right column text.".into()),
        ]
    );
    let h = d.block(BlockId(3)).unwrap();
    assert_eq!(
        h.prov.as_ref().unwrap().labelled_by.as_deref(),
        Some("ai:claude-haiku-5-5")
    );
    inverse.apply(&mut d).unwrap();
    assert_eq!(d, doc, "undo restores the document exactly");
}

fn batch_and_roles(
    doc: &Document,
    report: &ImportReport,
) -> (semantic::PageBatch, HashMap<BlockId, Role>) {
    let b = describe_with_budget(doc, report, 100_000).remove(0);
    let roles = doc.stories[0]
        .blocks
        .iter()
        .map(|b| (b.id, b.role))
        .collect();
    (b, roles)
}

fn with_blocks(f: impl FnOnce(&mut Vec<Value>)) -> String {
    let mut v: Value = serde_json::from_str(&good_answer()).unwrap();
    f(v["blocks"].as_array_mut().unwrap());
    v.to_string()
}

#[test]
fn validator_rejects_missing_duplicate_unknown_and_invalid() {
    let (doc, report) = sample();
    let (batch, roles) = batch_and_roles(&doc, &report);
    assert!(validate(&good_answer(), &batch, &roles, FAST_MODEL).is_ok());

    let missing = with_blocks(|b| {
        b.remove(0);
    });
    let e = validate(&missing, &batch, &roles, FAST_MODEL).unwrap_err();
    assert!(e.iter().any(|m| m.contains("missing ids 2")), "{e:?}");

    let dup = with_blocks(|b| {
        let x = b[1].clone();
        b.push(x);
    });
    let e = validate(&dup, &batch, &roles, FAST_MODEL).unwrap_err();
    assert!(e.iter().any(|m| m.contains("more than once")), "{e:?}");

    let unknown = with_blocks(|b| b.push(label(4242, "paragraph", None, 0.9)));
    let e = validate(&unknown, &batch, &roles, FAST_MODEL).unwrap_err();
    assert!(
        e.iter().any(|m| m.contains("unknown block id 4242")),
        "{e:?}"
    );

    let bad_role = with_blocks(|b| b[0]["role"] = json!("sidebar"));
    let e = validate(&bad_role, &batch, &roles, FAST_MODEL).unwrap_err();
    assert!(e.iter().any(|m| m.contains("unknown role")), "{e:?}");

    let bad_level = with_blocks(|b| b[1]["level"] = json!(9));
    assert!(validate(&bad_level, &batch, &roles, FAST_MODEL).is_err());

    // A paragraph cannot become a table; a figure cannot become a paragraph.
    let to_table = with_blocks(|b| b[0]["role"] = json!("table"));
    assert!(validate(&to_table, &batch, &roles, FAST_MODEL).is_err());
    let from_fig = with_blocks(|b| b[5]["role"] = json!("paragraph"));
    assert!(validate(&from_fig, &batch, &roles, FAST_MODEL).is_err());

    // Text is never accepted back from the model.
    let with_text = with_blocks(|b| b[0]["text"] = json!("rewritten"));
    let e = validate(&with_text, &batch, &roles, FAST_MODEL).unwrap_err();
    assert!(e[0].contains("unknown field"), "{e:?}");

    // Reading order must list every block of the page, once.
    let mut v: Value = serde_json::from_str(&good_answer()).unwrap();
    v["reading_order"] = json!([{"page": 3, "ids": [10]}]);
    assert!(validate(&v.to_string(), &batch, &roles, FAST_MODEL).is_err());
    v["reading_order"] = json!([{"page": 3, "ids": [10, 9, 10]}]);
    assert!(validate(&v.to_string(), &batch, &roles, FAST_MODEL).is_err());
    v["reading_order"] = json!([{"page": 3, "ids": [10, 4]}]);
    assert!(validate(&v.to_string(), &batch, &roles, FAST_MODEL).is_err());

    assert!(validate("not json", &batch, &roles, FAST_MODEL).is_err());
}

#[test]
fn invalid_answer_is_retried_with_errors() {
    let (doc, report) = sample();
    let missing = with_blocks(|b| {
        b.remove(0);
    });
    let mock = MockProvider::new(vec![ok(missing), ok(good_answer())]);
    let r = run_semantic_pass(
        &mock,
        &AiConfig::default(),
        &doc,
        &report,
        &SemanticOptions::default(),
        &yes,
    )
    .unwrap();
    assert_eq!(mock.calls(), 2);
    let retry = &mock.requests()[1];
    assert_eq!(retry.messages.len(), 3);
    let note = retry.messages[2].content[0]["text"].as_str().unwrap();
    assert!(note.contains("missing ids 2"));
    assert!(r.summary.fallback_batches.is_empty());
    assert_eq!(r.summary.merged, 1);
}

#[test]
fn repeated_failure_escalates_then_falls_back_to_rules() {
    let (doc, report) = sample();
    let bad = || ok(with_blocks(|b| b[0]["role"] = json!("sidebar")));
    let mock = MockProvider::new(vec![bad(), bad(), bad(), bad()]);
    let r = run_semantic_pass(
        &mock,
        &AiConfig::default(),
        &doc,
        &report,
        &SemanticOptions::default(),
        &yes,
    )
    .unwrap();
    assert_eq!(mock.calls(), 4);
    let models: Vec<String> = mock.requests().iter().map(|r| r.model.clone()).collect();
    assert_eq!(models, [FAST_MODEL, FAST_MODEL, STRONG_MODEL, STRONG_MODEL]);
    assert_eq!(r.summary.fallback_batches, vec![0]);
    assert_eq!(r.summary.escalated_batches, vec![0]);
    assert_eq!(r.command, Command::Batch(vec![]));
    assert!(!r.summary.notes.is_empty());
}

#[test]
fn low_confidence_escalates_to_strong_model() {
    let (doc, report) = sample();
    let unsure = with_blocks(|b| {
        for l in b.iter_mut() {
            l["confidence"] = json!(0.3);
        }
    });
    let mock = MockProvider::new(vec![
        ok(unsure),
        Ok(Response::text_only(STRONG_MODEL, good_answer())),
    ]);
    let r = run_semantic_pass(
        &mock,
        &AiConfig::default(),
        &doc,
        &report,
        &SemanticOptions::default(),
        &yes,
    )
    .unwrap();
    assert_eq!(mock.requests()[1].model, STRONG_MODEL);
    assert_eq!(r.labels[0].model, STRONG_MODEL);
    assert_eq!(r.summary.low_confidence, vec![BlockId(9)]);
}

#[test]
fn cancel_via_progress() {
    let (doc, report) = sample();
    let mock = MockProvider::new(vec![ok(good_answer())]);
    let r = run_semantic_pass(
        &mock,
        &AiConfig::default(),
        &doc,
        &report,
        &SemanticOptions::default(),
        &|_| false,
    );
    assert_eq!(r.unwrap_err(), AiError::Cancelled);
    assert_eq!(mock.calls(), 0);
}

#[test]
fn second_run_is_a_cache_hit() {
    let (doc, report) = sample();
    let dir = std::env::temp_dir().join(format!("pm-ai-cache-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let opts = SemanticOptions {
        cache_dir: Some(dir.clone()),
        ..SemanticOptions::default()
    };
    let cfg = AiConfig::default();
    let first = MockProvider::new(vec![ok(good_answer())]);
    let a = run_semantic_pass(&first, &cfg, &doc, &report, &opts, &yes).unwrap();
    assert_eq!(a.summary.cache_hits, 0);

    let second = MockProvider::new(vec![]);
    let b = run_semantic_pass(&second, &cfg, &doc, &report, &opts, &yes).unwrap();
    assert_eq!(second.calls(), 0);
    assert_eq!(b.summary.cache_hits, 1);
    assert_eq!(b.command, a.command);
    assert_eq!(b.summary.usd, 0.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn api_errors_propagate() {
    let (doc, report) = sample();
    let mock = MockProvider::new(vec![Err(AiError::BadKey("invalid x-api-key".into()))]);
    let e = run_semantic_pass(
        &mock,
        &AiConfig::default(),
        &doc,
        &report,
        &SemanticOptions::default(),
        &yes,
    )
    .unwrap_err();
    assert!(matches!(e, AiError::BadKey(_)));
}

#[test]
fn batches_cover_every_block_once_within_budget() {
    let mut d = Document::new(
        PageSetup::for_preset(&find_preset("A4").unwrap()),
        StyleSheet::book(Pt(10.0)),
    );
    d.add_story();
    for page in 1..=30 {
        for i in 0..8 {
            block(
                &mut d,
                page,
                Role::Paragraph,
                &format!("Page {page} block {i} ").repeat(12),
            );
        }
    }
    let report = ImportReport::default();
    let batches = describe_with_budget(&d, &report, 2000);
    assert!(batches.len() > 3);
    let mut ids: Vec<BlockId> = batches.iter().flat_map(|b| b.ids()).collect();
    assert_eq!(ids.len(), 240);
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 240);
    for b in &batches {
        // Whole pages per batch (8 blocks each) when a page fits the budget.
        assert_eq!(b.blocks.len() % 8, 0);
        assert!(b.est_tokens <= 2400, "{}", b.est_tokens);
    }
    // Every batch except the last shows the next block as context.
    assert!(batches[0].next.is_some());
    assert!(batches.last().unwrap().next.is_none());

    let est = estimate(&d, &report, &AiConfig::default());
    assert_eq!(est.blocks, 240);
    assert!(est.usd > 0.0 && est.usd < 0.05, "{}", est.usd);
}

#[test]
fn privacy_summary_and_rules_only() {
    let (doc, report) = sample();
    let p = privacy_summary(&doc, &report, &AiConfig::default());
    assert_eq!(p.destination, "api.anthropic.com");
    assert_eq!(p.blocks, 9);
    assert_eq!(p.pages, 3);
    assert!(!p.images);
    assert!(p.text.contains("no images"));
    assert!(p.to_string().contains("never"));

    let r = rules_only(&report);
    assert_eq!(r.command, Command::Batch(vec![]));
    assert_eq!(r.summary.low_confidence, vec![BlockId(3)]);
    assert!(r.summary.notes[0].contains("Rules-only"));
}

#[test]
fn hyphenated_split_joins_without_space() {
    let a = vec![Run::plain("an exam-")];
    let b = vec![Run::plain("ple of joining")];
    let j = semantic::join_runs(&a, &b);
    let t: String = j.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(t, "an exam-ple of joining");
    let j = semantic::join_runs(&[Run::plain("one")], &[Run::plain("Two")]);
    let t: String = j.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(t, "one Two");
}
