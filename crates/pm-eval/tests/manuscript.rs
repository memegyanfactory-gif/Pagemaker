//! MAN-60 / MAN-61: rule-based manuscript detection and every house style on
//! generated manuscripts. Words are never changed and layouts stay clean.

use pm_ai::provider::{MockProvider, Response};
use pm_ai::AiConfig;
use pm_eval::manuscript::{
    ai_score, corpus, count_accuracy, inline_f1, oracle_answer, score, typeset, Genre, Scored,
};

#[test]
fn manuscripts_are_detected_and_typeset_cleanly() {
    let samples = corpus(24);
    assert_eq!(samples.len(), 48);
    for g in [Genre::Novel, Genre::Memoir, Genre::Academic] {
        assert!(samples.iter().any(|s| s.truth.genre == g));
    }
    let planted: usize = samples.iter().map(|s| s.truth.inline.len()).sum();
    assert!(planted >= 40, "inline ground truth planted ({planted})");
    let scored: Vec<Scored> = samples
        .iter()
        .enumerate()
        .map(|(i, s)| score(s, i))
        .collect();
    let acc = |f: fn(&Scored) -> (usize, usize)| {
        count_accuracy(&scored.iter().map(f).collect::<Vec<_>>())
    };
    let rate = |f: fn(&Scored) -> bool| {
        scored.iter().filter(|s| f(s)).count() as f64 / scored.len() as f64
    };
    let chapters = acc(|s| s.chapters);
    let parts = acc(|s| s.parts);
    let breaks = acc(|s| s.scene_breaks);
    let editorial = acc(|s| s.editorial);
    let variants = acc(|s| s.variants);
    let dialogue = acc(|s| s.dialogue);
    let subtitles = acc(|s| s.subtitles);
    let epigraphs = acc(|s| s.epigraphs);
    let sections = acc(|s| s.sections);
    let (front, back, title) = (
        rate(|s| s.front_ok),
        rate(|s| s.back_ok),
        rate(|s| s.title_ok),
    );
    println!(
        "chapters {chapters:.3} parts {parts:.3} scene breaks {breaks:.3} editorial {editorial:.3} \
         variants {variants:.3} front {front:.3} back {back:.3} title {title:.3} \
         dialogue {dialogue:.3} chapter titles {subtitles:.3} epigraphs {epigraphs:.3} \
         sections {sections:.3} ({} manuscripts)",
        scored.len()
    );
    for s in &scored {
        assert_eq!(s.words_changed, 0, "{}: words changed", s.name);
        assert!(s.problems.is_empty(), "{}: {:?}", s.name, s.problems);
    }
    assert!(chapters >= 0.98, "chapters {chapters}");
    assert!(parts >= 0.95, "parts {parts}");
    assert!(breaks >= 0.95, "scene breaks {breaks}");
    assert!(editorial >= 0.95, "editorial {editorial}");
    assert!(variants >= 0.9, "variants {variants}");
    assert!(front >= 0.95 && back >= 0.95 && title >= 0.9);
    assert!(dialogue >= 0.95, "dialogue {dialogue}");
    assert!(subtitles >= 0.95, "chapter titles {subtitles}");
    assert!(epigraphs >= 0.95, "epigraphs {epigraphs}");
    assert!(sections >= 0.95, "sections {sections}");
}

#[test]
fn inline_f1_counts_pairs_once() {
    let t = |v: &[(&str, &str)]| -> Vec<(String, String)> {
        v.iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    };
    let truth = t(&[
        ("Foreign", "hygge"),
        ("Title", "Moby-Dick"),
        ("Title", "Moby-Dick"),
    ]);
    assert_eq!(inline_f1(&truth, &truth), (1.0, 1.0, 1.0));
    let (p, r, f) = inline_f1(
        &truth,
        &t(&[("Title", "Moby-Dick"), ("Foreign", "Moby-Dick")]),
    );
    assert_eq!((p, r), (0.5, 1.0 / 3.0));
    assert!((f - 0.4).abs() < 1e-9);
    assert_eq!(inline_f1(&[], &[]), (1.0, 1.0, 1.0));
    assert_eq!(inline_f1(&truth, &[]).2, 0.0);
}

/// MAN-61: the AI scoring path, offline. A model that labels exactly the
/// planted spans scores 1.0; spans it invents are thrown away by the
/// validator, and the author's words never change.
#[test]
fn ai_inline_scoring_path_with_a_mock_model() {
    let samples = corpus(6);
    let mut scored = 0;
    for s in samples.iter().filter(|s| !s.truth.inline.is_empty()) {
        let doc = typeset(s);
        let (n, _, _) = pm_ai::manuscript::estimate(&doc, &AiConfig::default());
        let answer = oracle_answer(&doc, &s.truth.inline, true);
        let mock = MockProvider::new(
            (0..n)
                .map(|_| Ok(Response::text_only("claude-haiku-5-5", answer.clone())))
                .collect(),
        );
        let r = ai_score(&mock, &AiConfig::default(), s).unwrap();
        assert_eq!(r.words_changed, 0, "{}", r.name);
        assert!(r.rejected >= 1, "{}: invented span rejected", r.name);
        let (p, rec, f1) = inline_f1(&r.truth, &r.found);
        assert_eq!(
            (p, rec, f1),
            (1.0, 1.0, 1.0),
            "{}: {:?} vs {:?}",
            r.name,
            r.truth,
            r.found
        );
        assert!(r.pages > 0 && r.batches == n);
        scored += 1;
    }
    assert!(scored >= 4, "scored {scored}");
}
