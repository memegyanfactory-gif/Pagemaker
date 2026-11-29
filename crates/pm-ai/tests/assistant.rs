//! Assistant, layout suggestion and metering tests — offline with the mock.

use pm_ai::*;
use pm_model::doc::{BlockId, Document, Role, Run, StyleSheet};
use pm_model::edit::History;
use pm_model::page::{find_preset, PageSetup};
use pm_model::units::Pt;
use serde_json::json;

fn doc() -> Document {
    let mut d = Document::new(
        PageSetup::for_preset(&find_preset("A5").unwrap()),
        StyleSheet::book(Pt(10.0)),
    );
    let s = d.add_story();
    d.push_block(s, Role::Heading(1), vec![Run::plain("A Short Book")]); // 2
    d.push_block(s, Role::Paragraph, vec![Run::plain("Chapter One")]); // 3
    d.push_block(s, Role::Paragraph, vec![Run::plain("It was a dark night.")]); // 4
    d
}

fn facts() -> LayoutFacts {
    LayoutFacts {
        pages: 3,
        overset: true,
        overset_from: Some(BlockId(4)),
        ..LayoutFacts::default()
    }
}

fn strong_text(t: &str) -> Result<Response, AiError> {
    Ok(Response::text_only(STRONG_MODEL, t))
}

#[test]
fn read_then_edit_proposes_one_undoable_batch() {
    let d = doc();
    let mock = MockProvider::new(vec![
        Ok(Response::tool_calls(
            STRONG_MODEL,
            vec![
                ("t1", "get_outline", json!({})),
                ("t2", "find_text", json!({"query": "chapter"})),
            ],
        )),
        Ok(Response::tool_calls(
            STRONG_MODEL,
            vec![
                (
                    "t3",
                    "set_role",
                    json!({"id": 3, "role": "heading", "level": 2}),
                ),
                (
                    "t4",
                    "set_style",
                    json!({"target": "body", "font_size": "9.5pt", "leading": 12.5}),
                ),
                (
                    "t5",
                    "set_page_size",
                    json!({"preset": "6x9", "orientation": "portrait"}),
                ),
            ],
        )),
        strong_text("Made \"Chapter One\" a level-2 heading and tightened the body to fit."),
    ]);
    let mut conv = Conversation::new();
    let cfg = AiConfig::default();
    let turn = Assistant::send(&mock, &cfg, &d, &facts(), &mut conv, "Fix the structure").unwrap();

    // Requests: strong model, cached system + conversation, tools declared, effort set.
    let reqs = mock.requests();
    assert_eq!(reqs.len(), 3);
    assert!(reqs
        .iter()
        .all(|r| r.model == STRONG_MODEL && r.cache_system && r.cache_conversation));
    assert_eq!(reqs[0].system, reqs[2].system, "system prompt is frozen");
    assert_eq!(reqs[0].tools, reqs[2].tools, "tool list is stable");
    assert_eq!(reqs[0].effort.as_deref(), Some("medium"));
    // The read tool's result reached the model.
    let results = &reqs[1].messages[2].content;
    assert_eq!(results[0]["tool_use_id"], "t1");
    assert!(results[0]["content"]
        .as_str()
        .unwrap()
        .contains("A Short Book"));
    assert!(results[1]["content"].as_str().unwrap().contains("\"id\":3"));

    assert_eq!(turn.changes.len(), 3, "{:?}", turn.changes);
    assert!(turn.reply.contains("level-2 heading"));
    assert!(!turn.truncated);
    assert_eq!(turn.tool_calls.len(), 5);
    assert!(
        turn.tool_calls.iter().all(|c| c.ok),
        "{:?}",
        turn.tool_calls
    );
    assert_eq!(conv.messages.len(), 6);

    // The document itself was not touched; the app applies the proposal.
    assert_eq!(d, doc());
    let mut applied = d.clone();
    let mut history = History::default();
    history
        .apply(&mut applied, "Assistant", turn.proposed.clone().unwrap())
        .unwrap();
    assert_eq!(applied.block(BlockId(3)).unwrap().role, Role::Heading(2));
    assert_eq!(applied.styles.body.font_size, Pt(9.5));
    assert!((applied.setup.size.width.to_in() - 6.0).abs() < 1e-9);
    history.undo(&mut applied).unwrap();
    assert_eq!(applied, d, "one undo step restores exactly");
    conv.mark_applied(true);
}

#[test]
fn insert_move_delete_round_trip() {
    let d = doc();
    let mock = MockProvider::new(vec![
        Ok(Response::tool_calls(
            STRONG_MODEL,
            vec![
                (
                    "a",
                    "insert_block",
                    json!({"after_id": 4, "role": "paragraph", "runs": [{"text": "The end.", "italic": true}]}),
                ),
                ("b", "move_block", json!({"id": 2, "after_id": 3})),
                ("c", "delete_block", json!({"id": 999})),
            ],
        )),
        strong_text("Done."),
    ]);
    let mut conv = Conversation::new();
    let turn = Assistant::send(
        &mock,
        &AiConfig::default(),
        &d,
        &facts(),
        &mut conv,
        "add an ending",
    )
    .unwrap();
    assert!(turn.tool_calls[0].result.contains("inserted block"));
    assert!(!turn.tool_calls[2].ok);
    let err = &mock.requests()[1].messages[2].content[2];
    assert_eq!(err["is_error"], true);
    assert_eq!(turn.changes.len(), 2);

    let mut applied = d.clone();
    let inverse = turn.proposed.unwrap().apply(&mut applied).unwrap();
    let texts: Vec<String> = applied.stories[0].blocks.iter().map(|b| b.text()).collect();
    assert_eq!(
        texts,
        [
            "Chapter One",
            "A Short Book",
            "It was a dark night.",
            "The end."
        ]
    );
    let new_id = applied.stories[0].blocks[3].id;
    assert!(turn.tool_calls[0].result.contains(&new_id.0.to_string()));
    inverse.apply(&mut applied).unwrap();
    assert_eq!(applied.stories, d.stories);
}

#[test]
fn templates_and_margins_via_tools() {
    let d = doc();
    let mock = MockProvider::new(vec![
        Ok(Response::tool_calls(
            STRONG_MODEL,
            vec![
                ("a", "apply_template", json!({"name": "Newsletter"})),
                ("b", "set_page_size", json!({"preset": "Letter"})),
                (
                    "c",
                    "set_margins",
                    json!({"all": "0.5in", "inside": "18mm"}),
                ),
                ("d", "set_columns", json!({"count": 3, "gutter": "4mm"})),
                ("e", "set_body_size", json!({"pt": 9})),
                ("f", "get_page_setup", json!({})),
                ("g", "get_styles", json!({})),
                ("h", "get_layout_stats", json!({})),
                ("i", "set_meta", json!({"title": "News"})),
            ],
        )),
        strong_text("Switched to a three-column newsletter."),
    ]);
    let mut conv = Conversation::new();
    let turn = Assistant::send(
        &mock,
        &AiConfig::default(),
        &d,
        &facts(),
        &mut conv,
        "newsletter",
    )
    .unwrap();
    assert!(
        turn.tool_calls.iter().all(|c| c.ok),
        "{:?}",
        turn.tool_calls
    );
    let results = &mock.requests()[1].messages[2].content;
    let setup = results[5]["content"].as_str().unwrap();
    assert!(setup.contains("\"preset\":\"Letter\"") && setup.contains("\"columns\":3"));
    assert!(results[6]["content"]
        .as_str()
        .unwrap()
        .contains("Newsletter"));
    assert!(results[7]["content"]
        .as_str()
        .unwrap()
        .contains("before the changes"));

    let mut applied = d.clone();
    turn.proposed.unwrap().apply(&mut applied).unwrap();
    assert_eq!(applied.styles.template, "Newsletter");
    assert_eq!(applied.setup.columns, 3);
    assert!((applied.setup.margins.left.to_mm() - 18.0).abs() < 1e-9);
    assert!((applied.setup.margins.top.to_in() - 0.5).abs() < 1e-9);
    assert!((applied.styles.body.font_size.0 - 9.0).abs() < 1e-9);
    assert_eq!(applied.meta.title, "News");
}

#[test]
fn iteration_cap_stops_the_loop() {
    let d = doc();
    let call = || {
        Ok(Response::tool_calls(
            STRONG_MODEL,
            vec![("x", "get_outline", json!({}))],
        ))
    };
    let mock = MockProvider::new(vec![call(), call(), call()]);
    let cfg = AiConfig {
        assistant_max_iterations: 2,
        ..AiConfig::default()
    };
    let mut conv = Conversation::new();
    let turn = Assistant::send(&mock, &cfg, &d, &facts(), &mut conv, "loop").unwrap();
    assert!(turn.truncated);
    assert_eq!(mock.calls(), 2);
    assert!(turn.proposed.is_none());
    // The next user message merges into the trailing tool-result turn.
    let mock2 = MockProvider::new(vec![strong_text("ok")]);
    Assistant::send(&mock2, &cfg, &d, &facts(), &mut conv, "go on").unwrap();
    let msgs = &mock2.requests()[0].messages;
    let last = msgs.last().unwrap();
    assert_eq!(last.content.last().unwrap()["text"], "go on");
    assert_eq!(last.content[0]["type"], "tool_result");
}

#[test]
fn errors_leave_history_untouched() {
    let d = doc();
    let mock = MockProvider::new(vec![Err(AiError::Network("offline".into()))]);
    let mut conv = Conversation::new();
    let e =
        Assistant::send(&mock, &AiConfig::default(), &d, &facts(), &mut conv, "hi").unwrap_err();
    assert!(e.to_string().contains("internet"));
    assert!(conv.messages.is_empty());
}

#[test]
fn fix_actions_send_canned_instructions() {
    let d = doc();
    let mock = MockProvider::new(vec![
        strong_text("a"),
        strong_text("b"),
        strong_text("c"),
        strong_text("d"),
    ]);
    let cfg = AiConfig::default();
    let mut conv = Conversation::new();
    fix_overset(&mock, &cfg, &d, &facts(), &mut conv).unwrap();
    tidy_widows(&mock, &cfg, &d, &facts(), &mut conv).unwrap();
    fix_heading_level(&mock, &cfg, &d, &facts(), &mut conv, BlockId(3)).unwrap();
    relabel_selection(
        &mock,
        &cfg,
        &d,
        &facts(),
        &mut conv,
        &[BlockId(3), BlockId(4)],
    )
    .unwrap();
    let t = conv.transcript();
    assert!(t[0].0 && t[0].1.contains("overset"));
    assert!(t[2].1.contains("widows"));
    assert!(t[4].1.contains("block 3"));
    assert!(t[6].1.contains("[3, 4]"));
}

#[test]
fn rejected_changes_are_reported_to_the_model() {
    let d = doc();
    let mock = MockProvider::new(vec![strong_text("a"), strong_text("b")]);
    let mut conv = Conversation::new();
    Assistant::send(&mock, &AiConfig::default(), &d, &facts(), &mut conv, "one").unwrap();
    conv.mark_applied(false);
    Assistant::send(&mock, &AiConfig::default(), &d, &facts(), &mut conv, "two").unwrap();
    let last = mock.requests()[1].messages.last().unwrap().clone();
    assert!(last.content[0]["text"]
        .as_str()
        .unwrap()
        .contains("rejected"));
    assert_eq!(conv.transcript().len(), 4);
}

#[test]
fn cost_cap_refuses_before_sending() {
    let mock = MockProvider::new(vec![strong_text("never")]);
    let spend = Spend {
        month: current_month(),
        usd: 9.99,
        ..Spend::default()
    };
    let metered = Metered::new(&mock, spend, Some(10.0));
    let d = doc();
    let mut conv = Conversation::new();
    let e = Assistant::send(
        &metered,
        &AiConfig::default(),
        &d,
        &facts(),
        &mut conv,
        "hi",
    )
    .unwrap_err();
    assert!(matches!(e, AiError::CapReached { .. }), "{e:?}");
    assert!(e.to_string().contains("cap"));
    assert_eq!(mock.calls(), 0);
}

#[test]
fn metering_accumulates_and_rolls_over() {
    let mock = MockProvider::new(vec![strong_text("a"), strong_text("b")]);
    let old = Spend {
        month: "2001-01".into(),
        usd: 500.0,
        ..Spend::default()
    };
    let metered = Metered::new(&mock, old, Some(1.0));
    let d = doc();
    let mut conv = Conversation::new();
    let t1 = Assistant::send(&metered, &AiConfig::default(), &d, &facts(), &mut conv, "a").unwrap();
    Assistant::send(&metered, &AiConfig::default(), &d, &facts(), &mut conv, "b").unwrap();
    let s = metered.spend();
    assert_eq!(s.month, current_month());
    assert_eq!(s.calls, 2);
    // 1000 in + 200 out on Opus 5.5 = $0.008 per call.
    assert!((t1.usd - 0.008).abs() < 1e-9, "{}", t1.usd);
    assert!((s.usd - 0.016).abs() < 1e-9);

    let path = std::env::temp_dir().join(format!("pm-ai-spend-{}.json", std::process::id()));
    s.save(&path).unwrap();
    assert_eq!(Spend::load(&path), s);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn layout_suggestion_uses_ai_when_valid_else_rules() {
    let d = doc();
    let page = find_preset("A4").unwrap().size();
    let cfg = AiConfig::default();
    let rules = suggest_layout(None, &cfg, &d, page);
    assert!(!rules.from_ai);

    let answer = json!({
        "template": "Report",
        "body_pt": 11,
        "margins_mm": {"top": 20, "bottom": 25, "inside": 28, "outside": 28},
        "columns": 1,
        "reason": "A report layout suits the short sections."
    });
    let mock = MockProvider::new(vec![strong_text(&answer.to_string())]);
    let s = suggest_layout(Some(&mock), &cfg, &d, page);
    assert!(s.from_ai, "{s:?}");
    assert_eq!(s.template, "Report");
    assert!(s.reason.contains("report"));
    let mut applied = d.clone();
    s.to_command(&d).apply(&mut applied).unwrap();
    assert_eq!(applied.styles.template, "Report");

    // A measure of ~130 characters is rejected → rules.
    let silly = json!({
        "template": "Book",
        "body_pt": 8,
        "margins_mm": {"top": 10, "bottom": 10, "inside": 5, "outside": 5},
        "columns": 1,
        "reason": "x"
    });
    let mock = MockProvider::new(vec![strong_text(&silly.to_string())]);
    let s = suggest_layout(Some(&mock), &cfg, &d, page);
    assert!(!s.from_ai);
    assert_eq!(s, rules);
}

#[test]
fn every_tool_has_a_closed_object_schema() {
    let defs = assistant::tool_defs();
    assert_eq!(defs.len(), 19);
    let mut names: Vec<&str> = defs.iter().map(|d| d.name.as_str()).collect();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 19);
    for d in &defs {
        assert_eq!(d.input_schema["type"], "object");
        assert_eq!(d.input_schema["additionalProperties"], false);
    }
}
