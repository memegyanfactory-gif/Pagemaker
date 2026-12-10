//! Manuscript evaluation (MAN-60, MAN-61, MAN-62): generated plain-text
//! novels, memoirs and academic chapters with known structure — title, front
//! matter, parts and chapters written in several styles (bare numbers with a
//! title line, numbered sections), epigraphs, dialogue, scene breaks in
//! several glyphs, notes to the editor, back matter, planted spelling
//! variants — and planted inline kinds (foreign words, titles of works,
//! terms, emphasis) as ground truth for the AI pass. Each is imported, run
//! through rule detection and every built-in house style, and scored:
//! structure found, words never changed, a clean layout at four trim sizes,
//! and (with a provider) inline-kind precision, recall and F1.

use pm_import::consistency;
use pm_import::manuscript::detect;
use pm_model::doc::{Document, Role, StyleSheet};
use pm_model::page::{find_preset, PageSetup};
use pm_model::stylepack::{apply, builtin_packs};
use pm_model::units::Pt;

use std::sync::atomic::AtomicBool;
use std::time::Instant;

use pm_ai::{AiConfig, AiError, Provider};
use serde_json::json;

use crate::emit::pdf::lay_out;
use crate::lexicon::{sentence, sentences};
use crate::matrix::{check_layout, Problem};
use crate::rng::Rng;

/// Kind of book a sample imitates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Genre {
    #[default]
    Novel,
    Memoir,
    Academic,
}

impl Genre {
    /// The built-in house style that suits it.
    pub fn pack(self) -> &'static str {
        match self {
            Genre::Novel => "Trade fiction",
            Genre::Memoir => "Memoir",
            Genre::Academic => "Academic",
        }
    }
}

/// What a generated manuscript contains.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Truth {
    pub genre: Genre,
    /// Paragraphs of spoken dialogue.
    pub dialogue: usize,
    /// Chapter titles on the line under a bare chapter number.
    pub subtitles: usize,
    /// Epigraphs (quote + attribution).
    pub epigraphs: usize,
    /// Numbered section headings ("2.1 Earlier work").
    pub sections: usize,
    /// Planted inline kinds: (character style, exact text).
    pub inline: Vec<(String, String)>,
    pub title: String,
    pub chapters: usize,
    pub parts: usize,
    pub scene_breaks: usize,
    pub front: Vec<String>,
    pub back: Vec<String>,
    pub editorial: usize,
    /// Planted variant groups (e.g. e-mail / email).
    pub variants: usize,
}

pub struct ManuscriptSample {
    pub name: String,
    pub text: String,
    pub truth: Truth,
}

const NUMBERS: [&str; 12] = [
    "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine", "Ten", "Eleven",
    "Twelve",
];
const ROMAN: [&str; 12] = [
    "I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X", "XI", "XII",
];
const BREAKS: [&str; 5] = ["* * *", "***", "#", "~", "* * * * *"];
const EDITORIAL: [&str; 4] = [
    "[TK: check the date of the flood]",
    "NOTE TO EDITOR: move this scene earlier?",
    "[insert map here]",
    "{{photo of the harbour}}",
];
const TITLES: [&str; 6] = [
    "The Lantern Keeper",
    "Salt and Iron",
    "A House by the Weir",
    "Notes from the Long Road",
    "The Quiet Year",
    "Northern Lights",
];

fn chapter_heading(r: &mut Rng, n: usize, style: usize) -> String {
    match style {
        0 => format!("Chapter {}", NUMBERS[n]),
        1 => format!("CHAPTER {}", n + 1),
        2 => format!("Chapter {}", ROMAN[n]),
        _ => format!("Chapter {}: {}", n + 1, crate::lexicon::heading(r)),
    }
}

const FOREIGN: [&str; 7] = [
    "Schadenfreude",
    "joie de vivre",
    "hygge",
    "saudade",
    "Weltanschauung",
    "sotto voce",
    "wabi-sabi",
];
const WORKS: [&str; 5] = [
    "Moby-Dick",
    "War and Peace",
    "The Odyssey",
    "Middlemarch",
    "Don Quixote",
];
const TERMS: [&str; 5] = [
    "path dependence",
    "longshore drift",
    "sediment flux",
    "regression to the mean",
    "epistemic closure",
];
const EMPHASIS: [&str; 3] = ["NEVER", "ALWAYS", "NOT"];

/// A sentence carrying one planted inline kind, recorded in the truth.
/// `academic` plants terms instead of emphasis.
fn plant_inline(r: &mut Rng, t: &mut Truth, academic: bool) -> String {
    let (kind, text, sentence) = match (r.below(3), academic) {
        (0, _) => {
            let x = *r.pick(&FOREIGN);
            (
                "Foreign",
                x,
                format!("There was a kind of {x} in the way the evening ended."),
            )
        }
        (1, _) => {
            let x = *r.pick(&WORKS);
            ("Title", x, format!("She had read {x} twice that winter."))
        }
        (_, true) => {
            let x = *r.pick(&TERMS);
            ("Term", x, format!("This is what geographers call {x}."))
        }
        (_, false) => {
            let x = *r.pick(&EMPHASIS);
            ("Emphasis", x, format!("I would {x} go back there."))
        }
    };
    t.inline.push((kind.to_string(), text.to_string()));
    sentence
}

/// A paragraph of dialogue (opens with a quotation mark that closes later).
fn dialogue(r: &mut Rng) -> String {
    let a = sentence(r);
    let b = sentence(r);
    format!(
        "\u{201c}{},\u{201d} my mother said. \u{201c}{}\u{201d}",
        a.trim_end_matches(['.', '?', '!']),
        b
    )
}

const MEMOIRS: [&str; 4] = [
    "A House of Small Rooms",
    "What the River Kept",
    "Summers at Kilbride",
    "My Father's Boat",
];
const EPIGRAPHS: [(&str, &str); 3] = [
    (
        "All journeys have secret destinations of which the traveller is unaware.",
        "Martin Buber",
    ),
    (
        "We do not remember days, we remember moments.",
        "Cesare Pavese",
    ),
    (
        "The past is never dead. It's not even past.",
        "William Faulkner",
    ),
];

/// A memoir: epigraph after the title, author's note, chapters as a bare
/// number or "Chapter N" with the chapter's title on the next line, dialogue.
pub fn memoir(seed: u64) -> ManuscriptSample {
    let mut r = Rng::new(seed);
    let mut ri = Rng::new(seed ^ 0x5EED);
    let mut t = Truth {
        genre: Genre::Memoir,
        title: MEMOIRS[seed as usize % MEMOIRS.len()].to_string(),
        ..Truth::default()
    };
    let mut out: Vec<String> = vec![t.title.clone()];
    if r.chance(0.7) {
        let (q, who) = *r.pick(&EPIGRAPHS);
        out.push(format!("\u{201c}{q}\u{201d}"));
        out.push(format!("\u{2014} {who}"));
        t.epigraphs += 1;
    }
    if r.chance(0.5) {
        out.push("Author's Note".into());
        out.push(sentences(&mut r, 3));
        t.front.push("Author's Note".into());
    }
    let style = r.below(2);
    let chapters = r.range(3, 6);
    for (c, word) in NUMBERS.iter().enumerate().take(chapters) {
        out.push(if style == 0 {
            format!("{}", c + 1)
        } else {
            format!("Chapter {word}")
        });
        out.push(crate::lexicon::heading(&mut r));
        t.chapters += 1;
        t.subtitles += 1;
        for k in 0..r.range(3, 5) {
            if k > 0 && r.chance(0.35) {
                out.push(dialogue(&mut r));
                t.dialogue += 1;
            } else {
                let n = r.range(3, 6);
                let mut p = sentences(&mut r, n);
                if ri.chance(0.4) {
                    p.push(' ');
                    p.push_str(&plant_inline(&mut ri, &mut t, false));
                }
                out.push(p);
            }
        }
        if r.chance(0.25) {
            out.push("* * *".into());
            t.scene_breaks += 1;
            out.push(sentences(&mut r, 3));
        }
    }
    out.push("Acknowledgements".into());
    out.push(sentences(&mut r, 2));
    t.back.push("Acknowledgements".into());
    ManuscriptSample {
        name: format!("memoir-{seed:02}"),
        text: out.join("\n\n") + "\n",
        truth: t,
    }
}

const PAPERS: [&str; 3] = [
    "Measuring Coastal Change",
    "Harbours and Their Hinterlands",
    "Forty Years of Shoreline Surveys",
];
const SECTIONS: [&str; 6] = [
    "Introduction",
    "Background",
    "Data and Methods",
    "Results",
    "Discussion",
    "Conclusion",
];

/// An academic chapter: abstract, numbered sections and subsections,
/// specialist terms, references.
pub fn academic(seed: u64) -> ManuscriptSample {
    let mut r = Rng::new(seed);
    let mut ri = Rng::new(seed ^ 0x5EED);
    let mut t = Truth {
        genre: Genre::Academic,
        title: PAPERS[seed as usize % PAPERS.len()].to_string(),
        ..Truth::default()
    };
    let mut out: Vec<String> = vec![t.title.clone()];
    out.push("Abstract".into());
    out.push(sentences(&mut r, 4));
    t.front.push("Abstract".into());
    let n = r.range(4, 6);
    for (i, name) in SECTIONS.iter().take(n).enumerate() {
        out.push(format!("{} {name}", i + 1));
        t.sections += 1;
        let subs = if i > 0 && r.chance(0.5) {
            r.range(1, 2)
        } else {
            0
        };
        for k in 0..=subs {
            if k > 0 {
                out.push(format!("{}.{k} {}", i + 1, crate::lexicon::heading(&mut r)));
                t.sections += 1;
            }
            for _ in 0..r.range(2, 3) {
                let m = r.range(3, 6);
                let mut p = sentences(&mut r, m);
                if ri.chance(0.4) {
                    p.push(' ');
                    p.push_str(&plant_inline(&mut ri, &mut t, true));
                }
                out.push(p);
            }
        }
        if r.chance(0.15) {
            out.push(EDITORIAL[r.below(EDITORIAL.len())].to_string());
            t.editorial += 1;
        }
    }
    out.push("References".into());
    out.push("Smith, J. (1999). Coasts and their keepers. Northern Press.".into());
    out.push("Okafor, A. (2014). Harbour records, 1850 to 1950. Tidewater.".into());
    t.back.push("References".into());
    ManuscriptSample {
        name: format!("academic-{seed:02}"),
        text: out.join("\n\n") + "\n",
        truth: t,
    }
}

/// One novel from a seed.
pub fn sample(seed: u64) -> ManuscriptSample {
    let mut r = Rng::new(seed);
    let mut ri = Rng::new(seed ^ 0x5EED);
    let mut t = Truth {
        title: TITLES[seed as usize % TITLES.len()].to_string(),
        ..Truth::default()
    };
    let mut out: Vec<String> = vec![t.title.clone()];
    if r.chance(0.7) {
        out.push("Dedication".into());
        out.push("For everyone who kept a light on.".into());
        t.front.push("Dedication".into());
    }
    if r.chance(0.4) {
        out.push("Preface".into());
        out.push(sentences(&mut r, 4));
        t.front.push("Preface".into());
    }
    let style = r.below(4);
    let parts = if r.chance(0.3) { 2 } else { 0 };
    let chapters = r.range(3, 7);
    let break_glyph = *r.pick(&BREAKS);
    // Plant a variant pair in roughly half the samples.
    let plant = r.chance(0.5);
    let mut planted = false;
    let mut c = 0;
    for part in NUMBERS.iter().take(parts.max(1)) {
        if parts > 0 {
            out.push(format!("Part {}", part));
            t.parts += 1;
        }
        for _ in 0..chapters.div_ceil(parts.max(1)) {
            if c >= chapters {
                break;
            }
            out.push(chapter_heading(&mut r, c, style));
            t.chapters += 1;
            let scenes = r.range(1, 3);
            for s in 0..scenes {
                if s > 0 {
                    out.push(break_glyph.to_string());
                    t.scene_breaks += 1;
                }
                for _ in 0..r.range(2, 5) {
                    let n = r.range(3, 7);
                    let mut para = sentences(&mut r, n);
                    if plant && !planted && c == 1 {
                        para.push_str(
                            " She sent an e-mail at dawn, then a second email, then a last email.",
                        );
                        planted = true;
                        t.variants += 1;
                    }
                    if ri.chance(0.25) {
                        para.push(' ');
                        para.push_str(&plant_inline(&mut ri, &mut t, false));
                    }
                    out.push(para);
                }
                if r.chance(0.2) {
                    out.push(EDITORIAL[r.below(EDITORIAL.len())].to_string());
                    t.editorial += 1;
                }
            }
            c += 1;
        }
    }
    if r.chance(0.6) {
        out.push("Acknowledgements".into());
        out.push(sentences(&mut r, 3));
        t.back.push("Acknowledgements".into());
    }
    if r.chance(0.3) {
        out.push("About the Author".into());
        out.push(sentences(&mut r, 2));
        t.back.push("About the Author".into());
    }
    ManuscriptSample {
        name: format!("manuscript-{seed:02}"),
        text: out.join("\n\n") + "\n",
        truth: t,
    }
}

/// `n` novels (the original corpus) plus `n / 2` memoirs and `n / 2`
/// academic chapters.
pub fn corpus(n: u64) -> Vec<ManuscriptSample> {
    let mut v: Vec<ManuscriptSample> = (1..=n).map(|s| sample(s * 7919)).collect();
    v.extend((1..=n / 2).map(|s| memoir(s * 104_729)));
    v.extend((1..=n / 2).map(|s| academic(s * 1_299_709)));
    v
}

/// Score for one manuscript.
#[derive(Debug, Clone, Default)]
pub struct Scored {
    pub name: String,
    pub chapters: (usize, usize),
    pub parts: (usize, usize),
    pub scene_breaks: (usize, usize),
    pub front_ok: bool,
    pub back_ok: bool,
    pub title_ok: bool,
    pub editorial: (usize, usize),
    pub variants: (usize, usize),
    pub dialogue: (usize, usize),
    pub subtitles: (usize, usize),
    pub epigraphs: (usize, usize),
    pub sections: (usize, usize),
    /// Words changed by detection + typesetting (must be 0).
    pub words_changed: usize,
    pub problems: Vec<Problem>,
}

fn words(doc: &Document) -> Vec<String> {
    doc.stories
        .iter()
        .flat_map(|s| s.blocks.iter())
        .filter(|b| b.role != Role::SceneBreak)
        .flat_map(|b| {
            b.text()
                .split_whitespace()
                .map(|w| {
                    w.chars()
                        .filter(|c| c.is_alphanumeric())
                        .collect::<String>()
                })
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
        })
        .collect()
}

pub const TRIMS: [&str; 4] = ["5 × 8 in", "6 × 9 in", "A5", "Letter"];

/// Import, detect, typeset with `pack_index` at each trim, and score.
pub fn score(s: &ManuscriptSample, pack_index: usize) -> Scored {
    let setup = PageSetup::for_preset(&find_preset("A5").unwrap());
    let imp = pm_import::import(
        s.text.as_bytes(),
        &format!("{}.txt", s.name),
        setup,
        StyleSheet::book(Pt(10.0)),
    )
    .expect("text imports");
    let mut doc = imp.doc;
    let before = words(&doc);
    let (cmd, found) = detect(&doc);
    cmd.apply(&mut doc).expect("detection applies");
    let variants = consistency::check(&doc).len();
    let mut out = Scored {
        name: s.name.clone(),
        chapters: (found.chapters, s.truth.chapters),
        parts: (found.parts, s.truth.parts),
        scene_breaks: (found.scene_breaks, s.truth.scene_breaks),
        front_ok: found.front_matter == s.truth.front,
        back_ok: found.back_matter == s.truth.back,
        title_ok: found.title.as_deref() == Some(s.truth.title.as_str()),
        editorial: (found.editorial.len(), s.truth.editorial),
        variants: (variants, s.truth.variants),
        dialogue: (found.count_styled("Dialogue"), s.truth.dialogue),
        subtitles: (found.subtitles, s.truth.subtitles),
        epigraphs: (found.epigraphs, s.truth.epigraphs),
        sections: (found.sections, s.truth.sections),
        ..Scored::default()
    };
    let packs = builtin_packs();
    for trim in TRIMS {
        let mut pack = packs[pack_index % packs.len()].clone();
        pack.trim = Some(trim.to_string());
        let mut d = doc.clone();
        apply(&d, &pack).apply(&mut d).expect("pack applies");
        let after = words(&d);
        out.words_changed = out.words_changed.max(
            before.len().abs_diff(after.len())
                + before.iter().zip(&after).filter(|(a, b)| a != b).count(),
        );
        let r = lay_out(&d);
        let size: &'static str = trim;
        out.problems.extend(check_layout(&d, &r, size));
    }
    out
}

/// Precision/recall-style accuracy over counts: matched / max(found, truth).
pub fn count_accuracy(pairs: &[(usize, usize)]) -> f64 {
    let (mut ok, mut all) = (0usize, 0usize);
    for &(f, t) in pairs {
        ok += f.min(t);
        all += f.max(t);
    }
    if all == 0 {
        1.0
    } else {
        ok as f64 / all as f64
    }
}

/// Inline kinds set in a document: (character style, text) for each stretch
/// of consecutive runs with one of the AI's character styles.
pub fn inline_found(doc: &Document) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for b in doc.stories.iter().flat_map(|s| s.blocks.iter()) {
        let mut cur: Option<(String, String)> = None;
        for r in &b.runs {
            let style = r
                .char_style
                .as_deref()
                .filter(|s| *s != "Lead-in" && pm_model::stylepack::INLINE_KINDS.contains(s));
            match (&mut cur, style) {
                (Some((k, t)), Some(s)) if k == s => t.push_str(&r.text),
                (_, s) => {
                    if let Some(x) = cur.take() {
                        out.push(x);
                    }
                    cur = s.map(|s| (s.to_string(), r.text.clone()));
                }
            }
        }
        out.extend(cur);
    }
    out
}

/// Precision, recall and F1 of found inline kinds against the truth,
/// matching (kind, text) pairs one to one.
pub fn inline_f1(truth: &[(String, String)], found: &[(String, String)]) -> (f64, f64, f64) {
    if truth.is_empty() && found.is_empty() {
        return (1.0, 1.0, 1.0);
    }
    let mut left: Vec<&(String, String)> = truth.iter().collect();
    let mut hit = 0usize;
    for f in found {
        if let Some(i) = left.iter().position(|t| *t == f) {
            left.swap_remove(i);
            hit += 1;
        }
    }
    let p = if found.is_empty() {
        0.0
    } else {
        hit as f64 / found.len() as f64
    };
    let r = if truth.is_empty() {
        0.0
    } else {
        hit as f64 / truth.len() as f64
    };
    let f1 = if p + r == 0.0 {
        0.0
    } else {
        2.0 * p * r / (p + r)
    };
    (p, r, f1)
}

/// Score of the AI reading pass on one manuscript.
#[derive(Debug, Clone, Default)]
pub struct AiScored {
    pub name: String,
    pub truth: Vec<(String, String)>,
    pub found: Vec<(String, String)>,
    /// Words changed by the AI pass (must be 0).
    pub words_changed: usize,
    pub pages: usize,
    pub batches: usize,
    pub rejected: usize,
    pub glosses: usize,
    pub usd: f64,
    pub secs: f64,
}

/// Import, detect and typeset with the genre's house style, as the app
/// does before the AI reads the manuscript.
pub fn typeset(s: &ManuscriptSample) -> Document {
    let setup = PageSetup::for_preset(&find_preset("A5").unwrap());
    let mut doc = pm_import::import(
        s.text.as_bytes(),
        &format!("{}.txt", s.name),
        setup,
        StyleSheet::book(Pt(10.0)),
    )
    .expect("text imports")
    .doc;
    let (cmd, _) = detect(&doc);
    cmd.apply(&mut doc).expect("detection applies");
    let pack = builtin_packs()
        .into_iter()
        .find(|p| p.name == s.truth.genre.pack())
        .expect("built-in pack");
    apply(&doc, &pack).apply(&mut doc).expect("pack applies");
    doc
}

/// Run the AI reading pass (the app's path: understanding, then the
/// suggestions recorded and applied) and score its inline kinds.
pub fn ai_score(
    provider: &dyn Provider,
    cfg: &AiConfig,
    s: &ManuscriptSample,
) -> Result<AiScored, AiError> {
    let mut doc = typeset(s);
    let before = words(&doc);
    let pages = lay_out(&doc).pages.len();
    let t0 = Instant::now();
    let u =
        pm_ai::manuscript::understand(provider, cfg, &doc, &|_, _| {}, &AtomicBool::new(false))?;
    let secs = t0.elapsed().as_secs_f64();
    let cmd = pm_import::suggest::add(&doc, pm_ai::manuscript::suggestions(&u));
    cmd.apply(&mut doc).expect("suggestions apply");
    let after = words(&doc);
    Ok(AiScored {
        name: s.name.clone(),
        truth: s.truth.inline.clone(),
        found: inline_found(&doc),
        words_changed: before.len().abs_diff(after.len())
            + before.iter().zip(&after).filter(|(a, b)| a != b).count(),
        pages,
        batches: u.batches,
        rejected: u.rejected,
        glosses: u.glosses.len(),
        usd: u.usd,
        secs,
    })
}

/// A model answer that labels exactly the planted spans (for offline tests
/// of the scoring path), plus `noise`: spans pointing at text that is not
/// there, which the validator must throw away.
pub fn oracle_answer(doc: &Document, truth: &[(String, String)], noise: bool) -> String {
    let mut spans = Vec::new();
    let mut used: Vec<(u64, String)> = Vec::new();
    for (kind, text) in truth {
        let hit =
            doc.stories.iter().flat_map(|s| s.blocks.iter()).find(|b| {
                b.text().contains(text.as_str()) && !used.contains(&(b.id.0, text.clone()))
            });
        if let Some(b) = hit {
            used.push((b.id.0, text.clone()));
            spans.push(json!({"block": b.id.0, "text": text, "kind": kind}));
        }
    }
    if noise {
        if let Some(b) = doc.stories.first().and_then(|s| s.blocks.get(1)) {
            spans.push(
                json!({"block": b.id.0, "text": "words the author never wrote", "kind": "Foreign"}),
            );
        }
    }
    json!({"spans": spans, "blocks": [], "glosses": [], "markers": []}).to_string()
}
