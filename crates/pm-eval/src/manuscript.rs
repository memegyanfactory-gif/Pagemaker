//! Manuscript evaluation (MAN-60, MAN-61): generated plain-text manuscripts
//! with known structure — title, front matter, parts and chapters written in
//! several styles, scene breaks in several glyphs, notes to the editor, back
//! matter and planted spelling variants. Each is imported, run through rule
//! detection and every built-in house style, and scored: structure found,
//! words never changed, and a clean layout at four trim sizes.

use pm_import::consistency;
use pm_import::manuscript::detect;
use pm_model::doc::{Document, Role, StyleSheet};
use pm_model::page::{find_preset, PageSetup};
use pm_model::stylepack::{apply, builtin_packs};
use pm_model::units::Pt;

use crate::emit::pdf::lay_out;
use crate::lexicon::sentences;
use crate::matrix::{check_layout, Problem};
use crate::rng::Rng;

/// What a generated manuscript contains.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Truth {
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

/// One manuscript from a seed.
pub fn sample(seed: u64) -> ManuscriptSample {
    let mut r = Rng::new(seed);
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

pub fn corpus(n: u64) -> Vec<ManuscriptSample> {
    (1..=n).map(|s| sample(s * 7919)).collect()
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
