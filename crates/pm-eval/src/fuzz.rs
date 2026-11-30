//! Fuzz-ish robustness checks (TEST-08): random byte mutations of generated
//! sources must never panic an importer.
//!
//! `pm-pdfin` already turns internal panics into errors with `catch_unwind`,
//! which would hide them; [`run_guarded`] installs a panic hook that counts
//! every panic on the calling thread — caught or not — so both kinds are seen.

use std::cell::Cell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Once;

use crate::corpus::{import_setup, Format};
use crate::emit::docx;
use crate::rng::Rng;

const XML_TOKENS: &[&[u8]] = &[
    b"<",
    b">",
    b"</w:p>",
    b"<w:p>",
    b"&",
    b"&amp",
    b"\"",
    b"<w:r>",
    b"</w:tbl>",
    b"<w:tbl>",
    b"<w:numPr><w:ilvl w:val=\"99\"/><w:numId w:val=\"77\"/></w:numPr>",
    b"<w:footnoteReference w:id=\"-5\"/>",
    b"w:val=\"-1\"",
    b"\x00",
    b"\xff\xfe",
    b"<w:gridSpan w:val=\"65535\"/>",
    b"<w:vMerge/>",
    b"<w:outlineLvl w:val=\"200\"/>",
];

const PDF_TOKENS: &[&[u8]] = &[
    b"obj",
    b"endobj",
    b"stream",
    b"endstream",
    b"/Length 999999",
    b" 0 R",
    b"xref",
    b"trailer",
    b"<<",
    b">>",
    b"[",
    b"]",
    b"(",
    b")",
    b"/Type /Page",
    b"-1",
    b"99999999999",
    b"%%EOF",
    b"/Filter /FlateDecode",
    b"BT",
    b"ET",
    b"Tj",
    b"TJ",
    b"Tf",
    b"cm",
    b"Do",
    b"q",
    b"Q",
];

const MD_TOKENS: &[&[u8]] = &[
    b"\n# ",
    b"\n- ",
    b"\n1. ",
    b"[^1]",
    b"[^1]: ",
    b"|",
    b"\n| --- |",
    b"```",
    b"> ",
    b"*",
    b"**",
    b"![](",
    b"<div>",
    b"\t",
    b"\r",
    b"\xf0\x9f",
    b"\xc3",
];

/// Apply 1–4 random edits: bit flips, random bytes, deletions, insertions of
/// format tokens, duplicated or swapped ranges, truncation.
pub fn mutate(r: &mut Rng, data: &[u8], tokens: &[&[u8]]) -> Vec<u8> {
    let mut d = data.to_vec();
    for _ in 0..r.range(1, 4) {
        if d.is_empty() {
            d.push(r.next_u64() as u8);
            continue;
        }
        let len = d.len();
        let at = r.below(len);
        match r.below(8) {
            0 => d[at] ^= 1 << r.below(8),
            1 => d[at] = r.next_u64() as u8,
            2 => {
                let n = r.range(1, 64.min(len - at));
                d.drain(at..at + n);
            }
            3 => {
                let t = r.pick(tokens);
                d.splice(at..at, t.iter().copied());
            }
            4 => {
                let n = r.range(1, 256.min(len - at));
                let chunk: Vec<u8> = d[at..at + n].to_vec();
                let to = r.below(d.len());
                d.splice(to..to, chunk);
            }
            5 => d.truncate(at.max(1)),
            6 => {
                for _ in 0..r.range(1, 16) {
                    let i = r.below(d.len());
                    d[i] = r.next_u64() as u8;
                }
            }
            _ => {
                let n = r.range(1, 32.min(len - at));
                let to = r.below(len.saturating_sub(n).max(1));
                let a: Vec<u8> = d[at..at + n].to_vec();
                let b: Vec<u8> = d[to..(to + n).min(d.len())].to_vec();
                if b.len() == n && (to + n <= at || at + n <= to) {
                    d[at..at + n].copy_from_slice(&b);
                    d[to..to + n].copy_from_slice(&a);
                }
            }
        }
    }
    d
}

/// Mutate one XML part of a DOCX (structure-aware: the zip stays valid, so the
/// XML readers see the damage instead of the zip CRC check rejecting it).
pub fn mutate_docx(r: &mut Rng, parts: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut parts = parts.to_vec();
    let xml: Vec<usize> = (0..parts.len())
        .filter(|&i| parts[i].0.ends_with(".xml") || parts[i].0.ends_with(".rels"))
        .collect();
    if xml.is_empty() {
        return docx::zip(&parts);
    }
    // Mostly the main document; sometimes styles, numbering, notes or rels.
    let i = if r.chance(0.5) {
        xml.iter()
            .copied()
            .find(|&i| parts[i].0 == "word/document.xml")
            .unwrap_or(xml[0])
    } else {
        *r.pick(&xml)
    };
    parts[i].1 = mutate(r, &parts[i].1, XML_TOKENS);
    if r.chance(0.1) {
        let k = r.below(parts.len());
        parts.remove(k);
    }
    docx::zip(&parts)
}

/// Tokens worth inserting for a format.
pub fn tokens_for(f: Format) -> &'static [&'static [u8]] {
    match f {
        Format::Pdf => PDF_TOKENS,
        Format::Docx | Format::DocxHand => XML_TOKENS,
        Format::Markdown | Format::Text => MD_TOKENS,
    }
}

thread_local! {
    static FUZZING: Cell<bool> = const { Cell::new(false) };
    static PANICS: Cell<usize> = const { Cell::new(0) };
    static LAST: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

fn install_hook() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if FUZZING.with(|f| f.get()) {
                PANICS.with(|p| p.set(p.get() + 1));
                let loc = info
                    .location()
                    .map(|l| format!("{}:{}", l.file(), l.line()))
                    .unwrap_or_default();
                let msg = info
                    .payload()
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| info.payload().downcast_ref::<String>().cloned())
                    .unwrap_or_default();
                LAST.with(|l| *l.borrow_mut() = format!("{msg} at {loc}"));
            } else {
                prev(info);
            }
        }));
    });
}

/// What happened when an importer was given a file.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// The importer returned (Ok or Err) instead of unwinding.
    pub returned: bool,
    pub ok: bool,
    /// Panics on this thread during the call, including ones the importer caught.
    pub panics: usize,
    pub last_panic: String,
}

/// Run `f` counting panics (caught inside or escaping).
pub fn run_guarded<T, E>(f: impl FnOnce() -> Result<T, E>) -> Outcome {
    install_hook();
    FUZZING.with(|x| x.set(true));
    PANICS.with(|p| p.set(0));
    LAST.with(|l| l.borrow_mut().clear());
    let r = catch_unwind(AssertUnwindSafe(f));
    FUZZING.with(|x| x.set(false));
    Outcome {
        returned: r.is_ok(),
        ok: matches!(r, Ok(Ok(_))),
        panics: PANICS.with(|p| p.get()),
        last_panic: LAST.with(|l| l.borrow().clone()),
    }
}

/// Feed `bytes` to every importer that could plausibly take them.
pub fn import_any(bytes: &[u8], format: Format) -> Outcome {
    let (setup, styles) = import_setup();
    match format {
        Format::Pdf => {
            let a = run_guarded(|| pm_pdfin::import_pdf(bytes, "fuzz.pdf", setup, styles));
            let b = run_guarded(|| pm_pdfin::extract(bytes));
            merge(a, b)
        }
        f => {
            let name = format!("fuzz.{}", f.ext());
            run_guarded(|| pm_import::import(bytes, &name, setup, styles))
        }
    }
}

fn merge(a: Outcome, b: Outcome) -> Outcome {
    Outcome {
        returned: a.returned && b.returned,
        ok: a.ok && b.ok,
        panics: a.panics + b.panics,
        last_panic: if a.last_panic.is_empty() {
            b.last_panic
        } else {
            a.last_panic
        },
    }
}
