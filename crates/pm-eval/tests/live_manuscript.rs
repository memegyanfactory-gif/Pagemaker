//! MAN-62: live evaluation of the AI reading pass on the generated corpus —
//! inline-kind precision, recall and F1, words changed (must be 0), and cost
//! and time per 100 pages. Ignored by default (it costs money); run with
//! `ANTHROPIC_API_KEY=… cargo test -p pm-eval --test live_manuscript -- --ignored --nocapture`.
//! `PM_LIVE_SAMPLES` sets how many manuscripts are read (default 6).

use pm_ai::{connect, AiConfig, ApiKey, Spend};
use pm_eval::manuscript::{ai_score, corpus, inline_f1, AiScored};

#[test]
#[ignore = "needs ANTHROPIC_API_KEY and network; costs a few cents"]
fn live_manuscript_reading() {
    let Some(key) = std::env::var("ANTHROPIC_API_KEY")
        .ok()
        .filter(|k| !k.trim().is_empty())
    else {
        eprintln!("ANTHROPIC_API_KEY not set; skipped");
        return;
    };
    let cfg = AiConfig {
        api_key: Some(ApiKey::new(key)),
        monthly_cap_usd: Some(2.0),
        ..AiConfig::default()
    };
    let n: usize = std::env::var("PM_LIVE_SAMPLES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(6);
    let provider = connect(&cfg, Spend::default()).unwrap();
    // Novels, memoirs and academic chapters in turn.
    let all = corpus(12);
    let (novels, rest) = all.split_at(12);
    let (memoirs, papers) = rest.split_at(6);
    let picked: Vec<_> = (0..n)
        .map(|i| match i % 3 {
            0 => &novels[i / 3 % novels.len()],
            1 => &memoirs[i / 3 % memoirs.len()],
            _ => &papers[i / 3 % papers.len()],
        })
        .collect();
    let mut runs: Vec<AiScored> = Vec::new();
    for s in picked {
        let r = ai_score(&provider, &cfg, s).expect("AI pass");
        let (p, rec, f1) = inline_f1(&r.truth, &r.found);
        println!(
            "{}: {} pages, {} batch(es), P {p:.2} R {rec:.2} F1 {f1:.2}, {} glosses, \
             {} rejected, ${:.4}, {:.1}s",
            r.name, r.pages, r.batches, r.glosses, r.rejected, r.usd, r.secs
        );
        assert_eq!(r.words_changed, 0, "{}: the AI changed words", r.name);
        runs.push(r);
    }
    let truth: Vec<_> = runs.iter().flat_map(|r| r.truth.clone()).collect();
    let found: Vec<_> = runs.iter().flat_map(|r| r.found.clone()).collect();
    let (p, rec, f1) = inline_f1(&truth, &found);
    let pages: usize = runs.iter().map(|r| r.pages).sum();
    let usd: f64 = runs.iter().map(|r| r.usd).sum();
    let secs: f64 = runs.iter().map(|r| r.secs).sum();
    let per100 = 100.0 / pages.max(1) as f64;
    println!(
        "inline kinds: P {p:.3} R {rec:.3} F1 {f1:.3} over {} planted; \
         ${:.3} and {:.0}s per 100 pages ({pages} pages read)",
        truth.len(),
        usd * per100,
        secs * per100
    );
    assert!(f1 >= 0.5, "inline-kind F1 {f1:.3}");
}
