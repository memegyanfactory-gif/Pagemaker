//! Helpers shared by the importer tests: page setup, zip building, a tiny PNG,
//! and the "no text lost" check.
#![allow(dead_code)]

use std::collections::HashMap;
use std::io::Write;

use pm_model::doc::{Block, Document, Role, StyleSheet};
use pm_model::import::Imported;
use pm_model::page::{find_preset, PageSetup};
use pm_model::Pt;

pub fn setup() -> PageSetup {
    PageSetup::for_preset(&find_preset("A5").unwrap())
}

pub fn sheet() -> StyleSheet {
    StyleSheet::book(Pt(10.0))
}

pub fn import(bytes: &[u8], name: &str) -> Imported {
    pm_import::import(bytes, name, setup(), sheet()).expect("import succeeds")
}

/// A zip with the given entries (deflated).
pub fn zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut buf = std::io::Cursor::new(Vec::new());
    {
        let mut z = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, data) in files {
            z.start_file(*name, opts).unwrap();
            z.write_all(data).unwrap();
        }
        z.finish().unwrap();
    }
    buf.into_inner()
}

/// A PNG header that is enough for `imagesize` (IHDR only).
pub fn png(w: u32, h: u32) -> Vec<u8> {
    let mut v = b"\x89PNG\r\n\x1a\n".to_vec();
    v.extend_from_slice(&13u32.to_be_bytes());
    v.extend_from_slice(b"IHDR");
    v.extend_from_slice(&w.to_be_bytes());
    v.extend_from_slice(&h.to_be_bytes());
    v.extend_from_slice(&[8, 2, 0, 0, 0]);
    v.extend_from_slice(&[0, 0, 0, 0]);
    v
}

fn block_text(b: &Block, out: &mut String) {
    out.push_str(&b.text());
    out.push('\n');
    if let Some(f) = &b.figure {
        out.push_str(&f.alt);
        out.push('\n');
    }
    if let Some(t) = &b.table {
        for c in t.rows.iter().flat_map(|r| r.cells.iter()) {
            for cb in &c.blocks {
                if let Some(f) = &cb.figure {
                    out.push_str(&f.alt);
                    out.push('\n');
                }
            }
        }
    }
}

/// Every piece of text the document holds: body, tables, notes, alt text, furniture.
pub fn all_text(doc: &Document) -> String {
    let mut s = String::new();
    for b in doc.stories.iter().flat_map(|st| st.blocks.iter()) {
        block_text(b, &mut s);
    }
    for n in &doc.notes {
        for b in &n.blocks {
            block_text(b, &mut s);
        }
    }
    for h in doc.furniture.headers.iter().chain(&doc.furniture.footers) {
        s.push_str(h);
        s.push('\n');
    }
    s.push_str(&doc.meta.title);
    s
}

/// Word tokens that contain a letter (typed list numbers and punctuation are not "text").
pub fn words(s: &str) -> HashMap<String, usize> {
    let mut m = HashMap::new();
    for w in s.split(|c: char| !c.is_alphanumeric() && c != '\'') {
        if w.chars().any(|c| c.is_alphabetic()) {
            *m.entry(w.to_string()).or_insert(0) += 1;
        }
    }
    m
}

/// Every word of `source` appears in the document at least as often.
pub fn assert_no_text_lost(source: &str, doc: &Document) {
    let have = words(&all_text(doc));
    for (w, n) in words(source) {
        let got = have.get(&w).copied().unwrap_or(0);
        assert!(
            got >= n,
            "word {w:?} appears {n}× in the source but {got}× in the document"
        );
    }
}

pub fn roles(doc: &Document) -> Vec<Role> {
    doc.stories[0].blocks.iter().map(|b| b.role).collect()
}

pub fn texts(doc: &Document) -> Vec<String> {
    doc.stories[0].blocks.iter().map(|b| b.text()).collect()
}

/// IDs are unique across blocks, cells, notes and assets.
pub fn assert_ids_unique(doc: &Document) {
    fn walk(b: &Block, ids: &mut Vec<u64>) {
        ids.push(b.id.0);
        if let Some(t) = &b.table {
            for c in t.rows.iter().flat_map(|r| r.cells.iter()) {
                for cb in &c.blocks {
                    walk(cb, ids);
                }
            }
        }
    }
    let mut ids = Vec::new();
    for s in &doc.stories {
        ids.push(s.id.0);
        for b in &s.blocks {
            walk(b, &mut ids);
        }
    }
    for n in &doc.notes {
        ids.push(n.id.0);
        for b in &n.blocks {
            walk(b, &mut ids);
        }
    }
    for a in &doc.assets {
        ids.push(a.id.0);
    }
    assert!(ids.iter().all(|&i| i != 0), "an ID was left at 0");
    let n = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), n, "duplicate IDs");
}
