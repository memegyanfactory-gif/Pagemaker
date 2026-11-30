//! Built-in word lists and a small grammar for realistic, varied English-like
//! text. No external data: everything here is written for this crate.
//!
//! The lists avoid words the importers treat specially at the start of a line
//! ("Chapter", "Part", "Figure", "Table", …) and contain no digits or hyphens,
//! so ground truth is unambiguous: a word lost or split by an importer is a real
//! error, not an artefact of the generator.

use crate::rng::Rng;

const NOUNS: &[&str] = &[
    "river",
    "village",
    "engine",
    "garden",
    "harbour",
    "letter",
    "mountain",
    "printer",
    "market",
    "window",
    "teacher",
    "museum",
    "bridge",
    "island",
    "forest",
    "machine",
    "council",
    "journey",
    "library",
    "station",
    "valley",
    "kitchen",
    "lantern",
    "meadow",
    "orchard",
    "painter",
    "pocket",
    "quarry",
    "railway",
    "school",
    "shadow",
    "signal",
    "summer",
    "theatre",
    "tower",
    "traveller",
    "winter",
    "workshop",
    "archive",
    "harvest",
    "compass",
    "notebook",
    "ledger",
    "chimney",
    "cellar",
    "courtyard",
    "festival",
    "glacier",
    "harmony",
    "horizon",
    "language",
    "measure",
    "network",
    "outline",
    "pattern",
    "question",
    "reader",
    "season",
    "surface",
    "texture",
    "volume",
    "weather",
    "editor",
    "author",
    "margin",
    "column",
    "paragraph",
    "sentence",
    "typeface",
    "spacing",
    "drawing",
    "picture",
    "colour",
    "paper",
    "binding",
    "cover",
    "folio",
    "proof",
    "draft",
    "chemist",
    "sailor",
    "farmer",
    "doctor",
    "student",
    "pilot",
    "baker",
    "miller",
    "weaver",
    "clockmaker",
    "surveyor",
    "merchant",
    "gardener",
    "musician",
    "neighbour",
    "stranger",
    "storm",
    "candle",
    "mirror",
    "ribbon",
    "basket",
    "saddle",
    "anchor",
    "barrel",
    "kettle",
    "method",
    "theory",
    "result",
    "sample",
    "process",
    "system",
    "problem",
    "answer",
    "detail",
    "evidence",
    "history",
    "memory",
    "silence",
    "balance",
    "distance",
    "moment",
    "purpose",
];

const ADJECTIVES: &[&str] = &[
    "quiet",
    "ancient",
    "bright",
    "careful",
    "distant",
    "early",
    "gentle",
    "heavy",
    "narrow",
    "patient",
    "rapid",
    "simple",
    "steady",
    "subtle",
    "tidy",
    "uneven",
    "vivid",
    "warm",
    "wide",
    "young",
    "clever",
    "curious",
    "elegant",
    "familiar",
    "generous",
    "hidden",
    "honest",
    "humble",
    "local",
    "modern",
    "natural",
    "obvious",
    "ordinary",
    "pleasant",
    "practical",
    "rare",
    "remote",
    "silver",
    "slender",
    "smooth",
    "solid",
    "strange",
    "sudden",
    "golden",
    "careless",
    "crooked",
    "faithful",
    "fragile",
    "grateful",
    "hollow",
    "lively",
    "lonely",
    "massive",
    "modest",
    "nimble",
    "orderly",
    "plain",
    "polished",
    "precise",
    "proud",
    "restless",
    "rough",
    "rustic",
    "secret",
    "serious",
    "sharp",
    "shallow",
    "sincere",
    "sturdy",
    "tender",
    "thorough",
    "useful",
    "weary",
];

/// Verbs as (present third person, past).
const VERBS: &[(&str, &str)] = &[
    ("carries", "carried"),
    ("follows", "followed"),
    ("measures", "measured"),
    ("opens", "opened"),
    ("prints", "printed"),
    ("reaches", "reached"),
    ("returns", "returned"),
    ("shapes", "shaped"),
    ("studies", "studied"),
    ("watches", "watched"),
    ("arranges", "arranged"),
    ("balances", "balanced"),
    ("collects", "collected"),
    ("describes", "described"),
    ("divides", "divided"),
    ("examines", "examined"),
    ("explains", "explained"),
    ("gathers", "gathered"),
    ("guides", "guided"),
    ("improves", "improved"),
    ("joins", "joined"),
    ("marks", "marked"),
    ("notices", "noticed"),
    ("prepares", "prepared"),
    ("protects", "protected"),
    ("records", "recorded"),
    ("repairs", "repaired"),
    ("reveals", "revealed"),
    ("settles", "settled"),
    ("supports", "supported"),
    ("tests", "tested"),
    ("turns", "turned"),
    ("visits", "visited"),
    ("welcomes", "welcomed"),
    ("builds", "built"),
    ("keeps", "kept"),
    ("finds", "found"),
    ("holds", "held"),
    ("brings", "brought"),
    ("leaves", "left"),
];

const ADVERBS: &[&str] = &[
    "slowly",
    "quietly",
    "rarely",
    "often",
    "carefully",
    "gladly",
    "nearly",
    "openly",
    "simply",
    "steadily",
    "suddenly",
    "gently",
    "boldly",
    "briefly",
    "clearly",
    "eagerly",
    "firmly",
    "freely",
    "kindly",
    "loosely",
    "neatly",
    "patiently",
    "plainly",
    "softly",
];

const PREPOSITIONS: &[&str] = &[
    "across", "after", "along", "around", "before", "behind", "beside", "beyond", "into", "near",
    "over", "through", "toward", "under", "within", "without", "between", "against",
];

const NAMES: &[&str] = &[
    "Ada", "Bruno", "Clara", "Dmitri", "Elena", "Farid", "Greta", "Hiro", "Ines", "Jonas", "Kofi",
    "Lena", "Marta", "Nils", "Olga", "Pavel", "Rosa", "Sami", "Tomas", "Vera",
];

const CONNECTORS: &[&str] = &[
    "and", "but", "while", "because", "although", "so", "yet", "whereas", "since", "until",
];

const OPENERS: &[&str] = &[
    "However",
    "Meanwhile",
    "Later",
    "Afterwards",
    "Indeed",
    "Still",
    "Often",
    "Sometimes",
    "Eventually",
    "Instead",
    "Moreover",
    "Nevertheless",
];

/// Words for code samples (identifiers).
pub const IDENTS: &[&str] = &[
    "total", "count", "index", "width", "height", "margin", "column", "result", "value", "line",
    "page", "frame", "story", "block", "style", "text", "glyph", "font", "size", "scale",
];

fn cap(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn noun_phrase(r: &mut Rng, out: &mut Vec<String>) {
    if r.chance(0.12) {
        out.push(r.pick(NAMES).to_string());
        return;
    }
    let definite = r.chance(0.6);
    let adj = r.chance(0.55).then(|| r.pick(ADJECTIVES).to_string());
    let noun = r.pick(NOUNS).to_string();
    let next = adj.as_deref().unwrap_or(&noun);
    let article = if definite {
        "the"
    } else if next.starts_with(['a', 'e', 'i', 'o', 'u']) {
        "an"
    } else {
        "a"
    };
    out.push(article.into());
    out.extend(adj);
    out.push(noun);
    if r.chance(0.2) {
        out.push("of".into());
        out.push("the".into());
        out.push(r.pick(NOUNS).to_string());
    }
}

fn clause(r: &mut Rng, out: &mut Vec<String>, past: bool) {
    noun_phrase(r, out);
    if r.chance(0.2) {
        out.push(r.pick(ADVERBS).to_string());
    }
    let (pres, pst) = *r.pick(VERBS);
    out.push(if past { pst } else { pres }.to_string());
    noun_phrase(r, out);
    if r.chance(0.5) {
        out.push(r.pick(PREPOSITIONS).to_string());
        noun_phrase(r, out);
    }
}

/// One sentence: capitalised, ending in a full stop (sometimes `?` or `!`).
pub fn sentence(r: &mut Rng) -> String {
    let mut w: Vec<String> = Vec::new();
    let past = r.chance(0.5);
    if r.chance(0.15) {
        w.push(format!("{},", r.pick(OPENERS)));
    }
    clause(r, &mut w, past);
    if r.chance(0.4) {
        if let Some(last) = w.last_mut() {
            last.push(',');
        }
        w.push(r.pick(CONNECTORS).to_string());
        clause(r, &mut w, past);
    }
    let mut s = w.join(" ");
    s = cap(&s);
    let end = if r.chance(0.04) {
        '?'
    } else if r.chance(0.02) {
        '!'
    } else {
        '.'
    };
    s.push(end);
    s
}

/// `n` sentences joined by spaces.
pub fn sentences(r: &mut Rng, n: usize) -> String {
    (0..n).map(|_| sentence(r)).collect::<Vec<_>>().join(" ")
}

/// A heading: 2–6 title-case words, no final punctuation.
pub fn heading(r: &mut Rng) -> String {
    let mut w: Vec<String> = Vec::new();
    match r.below(4) {
        0 => {
            w.push("The".into());
            w.push(cap(r.pick(ADJECTIVES)));
            w.push(cap(r.pick(NOUNS)));
        }
        1 => {
            w.push(cap(r.pick(NOUNS)));
            w.push("and".into());
            w.push(cap(r.pick(NOUNS)));
        }
        2 => {
            w.push(cap(r.pick(ADJECTIVES)));
            w.push(cap(r.pick(NOUNS)));
            w.push(r.pick(PREPOSITIONS).to_string());
            w.push("the".into());
            w.push(cap(r.pick(NOUNS)));
        }
        _ => {
            let (pres, _) = *r.pick(VERBS);
            w.push("How".into());
            w.push("the".into());
            w.push(cap(r.pick(NOUNS)));
            w.push(cap(pres));
        }
    }
    w.join(" ")
}

/// A short phrase (list items, table cells): 1–`max` words, no final stop.
pub fn phrase(r: &mut Rng, max: usize) -> String {
    let n = r.range(1, max.max(1));
    let mut w = Vec::new();
    for i in 0..n {
        let word = match i % 3 {
            0 => r.pick(ADJECTIVES).to_string(),
            1 => r.pick(NOUNS).to_string(),
            _ => r.pick(PREPOSITIONS).to_string(),
        };
        w.push(word);
    }
    // Never end on a preposition.
    if w.len() > 1 && PREPOSITIONS.contains(&w[w.len() - 1].as_str()) {
        w.pop();
    }
    cap(&w.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_look_like_sentences() {
        let mut r = Rng::new(1);
        for _ in 0..200 {
            let s = sentence(&mut r);
            assert!(s.chars().next().unwrap().is_uppercase());
            assert!(s.ends_with(['.', '?', '!']));
            assert!(!s.chars().any(|c| c.is_ascii_digit() || c == '-'));
        }
        let h = heading(&mut r);
        assert!(!h.ends_with('.'));
    }
}
