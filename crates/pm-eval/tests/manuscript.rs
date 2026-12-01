//! MAN-60 / MAN-61: rule-based manuscript detection and every house style on
//! generated manuscripts. Words are never changed and layouts stay clean.

use pm_eval::manuscript::{corpus, count_accuracy, score, Scored};

#[test]
fn manuscripts_are_detected_and_typeset_cleanly() {
    let samples = corpus(24);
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
    let (front, back, title) = (
        rate(|s| s.front_ok),
        rate(|s| s.back_ok),
        rate(|s| s.title_ok),
    );
    println!(
        "chapters {chapters:.3} parts {parts:.3} scene breaks {breaks:.3} editorial {editorial:.3} \
         variants {variants:.3} front {front:.3} back {back:.3} title {title:.3}"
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
}
