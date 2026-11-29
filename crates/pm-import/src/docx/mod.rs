//! In-house DOCX (OOXML WordprocessingML) reader, IMP-03..IMP-10.
//!
//! The package is opened with `zip`; every XML part is read once with
//! `quick-xml` events. Styles and numbering are parsed first so that the single
//! pass over `document.xml` can resolve formatting, headings and list numbers as
//! it goes. A rules pass then looks for hand-formatted structure (IMP-10).

mod body;
mod styles;

use std::collections::HashMap;

use pm_model::doc::{Block, NoteKind, Role, Run, StyleSheet};
use pm_model::import::{ImportError, Imported, SourceKind};
use pm_model::page::PageSetup;

use crate::common::{
    column_width, dir_of, fail, for_each_block_mut, prov, push_run, resolve_path,
    strip_prefix_bytes, typed_marker, Out, Package, Res,
};
use crate::xml::{Ev, Xml};
pub(crate) use body::field_link;
use body::{Ctx, Hints, Item, Part, Rel, Rels};
pub(crate) use styles::heading_level_from_name;
use styles::{Numbering, Styles};

fn rels_path(part: &str) -> String {
    let dir = dir_of(part);
    let name = &part[dir.len()..].trim_start_matches('/');
    if dir.is_empty() {
        format!("_rels/{name}.rels")
    } else {
        format!("{dir}/_rels/{name}.rels")
    }
}

fn read_rels(pkg: &mut Package, part: &str) -> Res<Rels> {
    let mut rels = Rels::new();
    let Some(src) = pkg.read_text(&rels_path(part))? else {
        return Ok(rels);
    };
    let mut x = Xml::new(&src);
    loop {
        match x.next()? {
            Ev::Start(t) if t.name.ends_with("Relationship") => {
                if let (Some(id), Some(target)) = (t.attr("Id"), t.attr("Target")) {
                    rels.insert(
                        id.to_string(),
                        Rel {
                            typ: t.attr("Type").unwrap_or_default().to_string(),
                            target: target.to_string(),
                            external: t
                                .attr("TargetMode")
                                .is_some_and(|m| m.eq_ignore_ascii_case("External")),
                        },
                    );
                }
            }
            Ev::Eof => break,
            _ => {}
        }
    }
    Ok(rels)
}

/// Package paths of the relationships of `part` whose type ends with `suffix`.
fn rel_paths(rels: &Rels, part: &str, suffix: &str) -> Vec<String> {
    let mut v: Vec<String> = rels
        .values()
        .filter(|r| !r.external && r.typ.ends_with(suffix))
        .map(|r| resolve_path(dir_of(part), &r.target))
        .collect();
    v.sort();
    v.dedup();
    v
}

/// Is this zip a Word document? (used by `sniff`)
pub(crate) fn is_docx(pkg: &Package) -> bool {
    pkg.has("word/document.xml")
}

fn core_props(pkg: &mut Package, path: &str) -> (String, String) {
    let Ok(Some(src)) = pkg.read_text(path) else {
        return Default::default();
    };
    let mut x = Xml::new(&src);
    let (mut title, mut author) = (String::new(), String::new());
    while let Ok(ev) = x.next() {
        match ev {
            Ev::Start(t) if t.name == "dc:title" => title = x.text().unwrap_or_default(),
            Ev::Start(t) if t.name == "dc:creator" => author = x.text().unwrap_or_default(),
            Ev::Eof => break,
            _ => {}
        }
    }
    (title.trim().to_string(), author.trim().to_string())
}

pub(crate) fn import(
    bytes: &[u8],
    file_name: &str,
    setup: PageSetup,
    sheet: StyleSheet,
) -> Result<Imported, ImportError> {
    let mut pkg = Package::open(bytes)?;
    let root_rels = read_rels(&mut pkg, "")?;
    let main = rel_paths(&root_rels, "", "/officeDocument")
        .into_iter()
        .find(|p| pkg.has(p))
        .unwrap_or_else(|| "word/document.xml".to_string());
    let src = pkg
        .read_text(&main)?
        .ok_or_else(|| fail("not a Word document: word/document.xml is missing"))?;
    let rels = read_rels(&mut pkg, &main)?;
    let mut out = Out::new(setup, sheet, file_name);

    let styles = match rel_paths(&rels, &main, "/styles").first() {
        Some(p) => match pkg.read_text(p)? {
            Some(s) => Styles::parse(&s).unwrap_or_else(|e| {
                out.warn(format!(
                    "styles could not be read ({e}); formatting may be missing"
                ));
                Styles::default()
            }),
            None => Styles::default(),
        },
        None => Styles::default(),
    };
    let numbering = match rel_paths(&rels, &main, "/numbering").first() {
        Some(p) => match pkg.read_text(p)? {
            Some(s) => Numbering::parse(&s).unwrap_or_else(|e| {
                out.warn(format!("list definitions could not be read ({e})"));
                Numbering::default()
            }),
            None => Numbering::default(),
        },
        None => Numbering::default(),
    };
    let core = rel_paths(&root_rels, "", "/core-properties")
        .into_iter()
        .next()
        .unwrap_or_else(|| "docProps/core.xml".to_string());
    let (title, author) = core_props(&mut pkg, &core);
    out.doc.meta.title = title;
    out.doc.meta.author = author;

    let mut cx = Ctx {
        out,
        pkg,
        styles,
        numbering,
        assets: HashMap::new(),
        pending_notes: HashMap::new(),
        note_ids: HashMap::new(),
        text_width_twips: None,
    };

    // Notes first, so references in the body can be linked as they are met (IMP-06).
    for (suffix, endnote) in [("/footnotes", false), ("/endnotes", true)] {
        for path in rel_paths(&rels, &main, suffix) {
            let Some(src) = cx.pkg.read_text(&path)? else {
                continue;
            };
            let prels = read_rels(&mut cx.pkg, &path)?;
            let mut x = Xml::new(&src);
            let r = Part::new(&mut cx, &prels, dir_of(&path), false).notes(&mut x, endnote);
            if let Err(e) = r {
                cx.out
                    .warn(format!("notes in {path} could not be read fully ({e})"));
            }
        }
    }

    // Headers and footers go to page furniture, never into the body (IMP-09).
    for (suffix, footer) in [("/header", false), ("/footer", true)] {
        for path in rel_paths(&rels, &main, suffix) {
            let Some(src) = cx.pkg.read_text(&path)? else {
                continue;
            };
            let prels = Rels::new();
            let mut x = Xml::new(&src);
            let text = Part::new(&mut cx, &prels, dir_of(&path), false)
                .furniture()
                .furniture_text(&mut x);
            match text {
                Ok(t) if !t.is_empty() => {
                    let list = if footer {
                        &mut cx.out.doc.furniture.footers
                    } else {
                        &mut cx.out.doc.furniture.headers
                    };
                    if !list.contains(&t) {
                        list.push(t);
                    }
                }
                Ok(_) => {}
                Err(e) => cx.out.warn(format!("{path} could not be read ({e})")),
            }
        }
    }

    // The body, in one pass.
    let mut items = Vec::new();
    {
        let mut x = Xml::new(&src);
        Part::new(&mut cx, &rels, dir_of(&main), true).document(&mut x, &mut items)?;
    }

    let Ctx {
        mut out,
        mut pending_notes,
        text_width_twips,
        ..
    } = cx;

    rules_pass(&mut out, items);

    // Notes nobody references are kept, not dropped.
    if !pending_notes.is_empty() {
        let mut keys: Vec<(bool, String)> = pending_notes.keys().cloned().collect();
        keys.sort_by_key(|(e, id)| (*e, id.parse::<i64>().unwrap_or(i64::MAX), id.clone()));
        let mut kept = 0;
        for k in keys {
            let blocks = pending_notes.remove(&k).unwrap_or_default();
            if blocks.iter().any(|b| !b.text().trim().is_empty()) {
                let kind = if k.0 {
                    NoteKind::Endnote
                } else {
                    NoteKind::Footnote
                };
                out.doc.add_note(kind, blocks);
                kept += 1;
            }
        }
        if kept > 0 {
            out.warn(format!(
                "{kept} note(s) are not referenced from the text; kept without a mark"
            ));
        }
    }

    finish_figures(&mut out, text_width_twips);
    Ok(out.finish(SourceKind::Docx, file_name))
}

/// Figure widths were stored as minus the extent in points; turn them into a
/// fraction of the source text width (or our column if the source has none).
fn finish_figures(out: &mut Out, text_width_twips: Option<f64>) {
    let measure = text_width_twips
        .map(|t| t / 20.0)
        .unwrap_or_else(|| column_width(&out.doc.setup));
    for_each_block_mut(&mut out.doc, &mut |b| {
        if let Some(f) = &mut b.figure {
            if f.width < 0.0 {
                f.width = ((-f.width as f64) / measure).clamp(0.05, 1.0) as f32;
            }
        }
    });
}

/// Plain body paragraph that no style explained.
fn is_plain(it: &Item) -> bool {
    it.block.role == Role::Paragraph && !it.hints.explicit
}

fn all_mono(h: &Hints) -> bool {
    h.chars > 0 && h.mono == h.chars
}

/// Most common character size (half-points) among plain paragraphs.
fn body_size(items: &[Item]) -> Option<f64> {
    let mut by_size: HashMap<u64, u64> = HashMap::new();
    for it in items.iter().filter(|i| is_plain(i)) {
        if let Some(s) = it.hints.avg_size() {
            *by_size.entry(s.round() as u64).or_default() += it.hints.chars as u64;
        }
    }
    by_size
        .into_iter()
        .max_by_key(|&(s, n)| (n, s))
        .map(|(s, _)| s as f64)
}

/// IMP-10: a short one-line paragraph that is all bold or clearly larger than the
/// body, without a final period, is probably a heading typed by hand.
fn fake_heading(h: &Hints, text: &str, body: Option<f64>) -> Option<u8> {
    let t = text.trim();
    let letters = t.chars().filter(|c| c.is_alphabetic()).count();
    if letters < 2
        || t.chars().count() > 90
        || t.contains('\n')
        || t.split_whitespace().count() > 12
        || t.ends_with(['.', ',', ';', ':'])
        || typed_marker(t).is_some_and(|m| !m.ordered)
    {
        return None;
    }
    let ratio = match (h.avg_size(), body) {
        (Some(s), Some(b)) if b > 0.0 => s / b,
        _ => 1.0,
    };
    let bold = h.chars > 0 && h.bold == h.chars;
    if ratio >= 1.6 {
        Some(1)
    } else if ratio >= 1.3 {
        Some(2)
    } else if ratio >= 1.15 || bold {
        Some(3)
    } else {
        None
    }
}

/// Merge runs of consecutive code paragraphs into one block, keeping line breaks.
fn merge_code(a: &mut Block, b: Block) {
    push_run(&mut a.runs, Run::plain("\n"));
    for r in b.runs {
        push_run(&mut a.runs, r);
    }
}

/// Rules for hand-formatted documents (IMP-10), list restarts, page-break
/// clean-up; then the blocks go into the story.
fn rules_pass(out: &mut Out, items: Vec<Item>) {
    // Page breaks: none at the start or end, never two in a row.
    let mut cleaned: Vec<Item> = Vec::with_capacity(items.len());
    for it in items {
        if it.block.role == Role::PageBreak
            && cleaned
                .last()
                .is_none_or(|l| l.block.role == Role::PageBreak)
        {
            continue;
        }
        cleaned.push(it);
    }
    while cleaned
        .last()
        .is_some_and(|l| l.block.role == Role::PageBreak)
    {
        cleaned.pop();
    }

    let body = body_size(&cleaned);
    let mut blocks: Vec<Block> = Vec::with_capacity(cleaned.len());
    let mut values: Vec<Option<u32>> = Vec::with_capacity(cleaned.len());
    let mut flags: Vec<(usize, String)> = Vec::new();
    let mut prev_code_rule = false;
    for it in cleaned {
        let source_style = it.block.prov.as_ref().and_then(|p| p.source_style.clone());
        let mono = is_plain(&it) && all_mono(&it.hints);
        // Consecutive code paragraphs (by style or by monospaced font) → one block.
        if mono || it.block.role == Role::Code {
            if let Some(last) = blocks.last_mut() {
                if last.role == Role::Code && (prev_code_rule == mono) {
                    merge_code(last, it.block);
                    continue;
                }
            }
            let mut b = it.block;
            if mono {
                b.role = Role::Code;
                b.prov = prov("rules", source_style.as_deref(), 0.7);
                flags.push((blocks.len(), "monospaced paragraphs look like code".into()));
            }
            prev_code_rule = mono;
            blocks.push(b);
            values.push(None);
            continue;
        }
        let mut b = it.block;
        let mut value = it.hints.list_value;
        if b.role == Role::Paragraph && !it.hints.explicit {
            let text = b.text();
            if let Some(level) = fake_heading(&it.hints, &text, body) {
                b.role = Role::Heading(level);
                b.prov = prov("rules", source_style.as_deref(), 0.6);
                flags.push((
                    blocks.len(),
                    "short bold or large one-line paragraph looks like a heading".into(),
                ));
            } else if let Some(m) = typed_marker(text.trim_start()) {
                let lead = text.len() - text.trim_start().len();
                strip_prefix_bytes(&mut b.runs, lead + m.len);
                let level = ((it.hints.ind_left + 360) / 720).clamp(1, 6) as u8;
                b.role = Role::ListItem {
                    level,
                    ordered: m.ordered,
                };
                b.prov = prov("rules", source_style.as_deref(), 0.7);
                value = m.value;
                flags.push((
                    blocks.len(),
                    "typed list marker turned into a list item".into(),
                ));
            }
        }
        blocks.push(b);
        values.push(value);
    }
    crate::common::fix_list_starts(&mut blocks, &values);
    for b in blocks {
        out.push(b);
    }
    out.flags.extend(flags);
}
