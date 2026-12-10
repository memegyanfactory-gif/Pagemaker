//! Polish after typesetting (MAN-33, deterministic part): a chapter that ends
//! with one or two lines alone on a page (a "runt") is pulled back by setting
//! its last few paragraphs a little tighter, more paragraphs each round, until
//! the lines fit or the round cap is reached ("tighter" = one line fewer than
//! the optimum where the line breaker can manage it, as TeX's looseness, plus
//! a touch of tracking). Text is never changed; the fix is
//! a named paragraph style ("Body tight") applied to those paragraphs, so it is
//! visible, undoable and easy to remove.

use std::collections::{BTreeSet, HashMap};

use pm_model::doc::{BlockId, Document, NamedStyle, Role};
use pm_model::edit::Command;

use crate::{layout, FlowOptions, Fonts, LayoutCache, LayoutResult};
use pm_text::font::FontBook;

/// Name of the tightened body style.
pub const TIGHT: &str = pm_model::stylepack::TIGHT_STYLE;
/// Letter spacing of the tight style, thousandths of an em.
const TIGHT_TRACKING: f32 = -5.0;
/// Most lines a chapter may leave alone on its last page.
const RUNT_LINES: usize = 2;

/// Chapters: (heading block, the blocks of the chapter in order).
fn chapters(doc: &Document) -> Vec<(BlockId, Vec<BlockId>)> {
    let Some(story) = doc.stories.first() else {
        return Vec::new();
    };
    let mut out: Vec<(BlockId, Vec<BlockId>)> = Vec::new();
    for b in &story.blocks {
        let st = doc.styles.for_block(b);
        if b.role.is_heading() && (st.break_before || st.start_recto) {
            out.push((b.id, Vec::new()));
        }
        if let Some(c) = out.last_mut() {
            c.1.push(b.id);
        }
    }
    out
}

/// Chapters whose last page holds at most `RUNT_LINES` lines.
fn runts(doc: &Document, r: &LayoutResult) -> Vec<BlockId> {
    let mut lines_of: HashMap<BlockId, Vec<usize>> = HashMap::new();
    for l in &r.lines {
        lines_of.entry(l.block).or_default().push(l.page);
    }
    let mut out = Vec::new();
    for (head, blocks) in chapters(doc) {
        let pages: Vec<usize> = blocks
            .iter()
            .flat_map(|b| lines_of.get(b).cloned().unwrap_or_default())
            .collect();
        let distinct: BTreeSet<usize> = pages.iter().copied().collect();
        if distinct.len() < 2 {
            continue;
        }
        let last = *distinct.iter().next_back().unwrap();
        let on_last = pages.iter().filter(|p| **p == last).count();
        if on_last <= RUNT_LINES {
            out.push(head);
        }
    }
    out
}

/// What polishing did.
#[derive(Debug, Clone, Default)]
pub struct Polished {
    /// Chapters that ended with a runt before polishing.
    pub found: usize,
    /// Of those, how many were fixed.
    pub fixed: usize,
    /// Paragraphs set tighter.
    pub paragraphs: usize,
}

impl Polished {
    pub fn lines(&self) -> Vec<String> {
        if self.found == 0 {
            return vec!["Polish: no chapter ends with a line or two alone on a page".into()];
        }
        let mut v = vec![format!(
            "Polish: {} of {} chapter endings with a lone line or two pulled back ({} paragraph{} set slightly tighter, style \u{201c}{TIGHT}\u{201d})",
            self.fixed,
            self.found,
            self.paragraphs,
            if self.paragraphs == 1 { "" } else { "s" }
        )];
        if self.fixed < self.found {
            v.push(format!(
                "{} chapter ending{} still short; consider an edit or a different trim",
                self.found - self.fixed,
                if self.found - self.fixed == 1 {
                    ""
                } else {
                    "s"
                }
            ));
        }
        v
    }
}

/// Polish `doc`: returns the command (empty batch when nothing to do) and a summary.
pub fn polish(
    doc: &Document,
    book: &FontBook,
    fonts: &Fonts,
    opts: &FlowOptions,
    rounds: usize,
) -> (Command, Polished) {
    let mut cache = LayoutCache::default();
    let r = layout(doc, book, fonts, &mut cache, opts);
    let todo = runts(doc, &r);
    let mut out = Polished {
        found: todo.len(),
        ..Polished::default()
    };
    if todo.is_empty() {
        return (Command::Batch(Vec::new()), out);
    }
    let chapters: HashMap<BlockId, Vec<BlockId>> = chapters(doc).into_iter().collect();
    // Plain body paragraphs of each runt chapter, last first.
    let candidates = |head: &BlockId| -> Vec<BlockId> {
        chapters
            .get(head)
            .map(|bs| {
                bs.iter()
                    .rev()
                    .filter(|id| {
                        doc.block(**id).is_some_and(|b| {
                            b.role == Role::Paragraph
                                && pm_model::stylepack::is_body_like(b.style.as_deref())
                                && !b.hidden
                        })
                    })
                    .copied()
                    .collect()
            })
            .unwrap_or_default()
    };
    // The style, added to a scratch copy we lay out each round.
    let mut base = doc.clone();
    let mut styles = base.styles.clone();
    if styles.named(TIGHT).is_none() {
        let mut st = styles.body.clone();
        st.tracking = (st.tracking + TIGHT_TRACKING).max(-40.0);
        st.looseness = -1;
        styles.custom.push(NamedStyle {
            name: TIGHT.into(),
            based_on: None,
            next: None,
            style: st,
        });
    }
    base.styles = styles.clone();
    let mut chosen: HashMap<BlockId, usize> = HashMap::new(); // chapter -> paragraphs tightened
    let mut open: Vec<BlockId> = todo.clone();
    for round in 1..=rounds.max(1) {
        let n = 2 * round;
        let mut d = base.clone();
        for head in todo.iter() {
            let k = if open.contains(head) {
                n
            } else {
                chosen.get(head).copied().unwrap_or(0)
            };
            for id in candidates(head).into_iter().take(k) {
                if let Some(b) = d.stories[0].blocks.iter_mut().find(|b| b.id == id) {
                    b.style = Some(TIGHT.into());
                }
            }
            if open.contains(head) {
                chosen.insert(*head, n);
            }
        }
        let r = layout(&d, book, fonts, &mut cache, opts);
        let still = runts(&d, &r);
        open.retain(|h| still.contains(h));
        if open.is_empty() {
            break;
        }
    }
    // Chapters that never got fixed are left as they were.
    let fixed: Vec<BlockId> = todo.iter().filter(|h| !open.contains(h)).copied().collect();
    out.fixed = fixed.len();
    if fixed.is_empty() {
        return (Command::Batch(Vec::new()), out);
    }
    let mut cmds = Vec::new();
    if doc.styles.named(TIGHT).is_none() {
        cmds.push(Command::SetStyles(Box::new(styles)));
    }
    for head in fixed {
        let k = chosen.get(&head).copied().unwrap_or(0);
        for id in candidates(&head).into_iter().take(k) {
            out.paragraphs += 1;
            cmds.push(Command::SetBlockStyle {
                block: id,
                style: Some(TIGHT.into()),
            });
        }
    }
    (Command::Batch(cmds), out)
}

/// Name of the loosened body style (one line more than the optimum), used by
/// the AI follow-up to push more lines onto a chapter's last page.
pub const LOOSE: &str = pm_model::stylepack::LOOSE_STYLE;

/// A chapter still ending with a runt, as facts for the AI follow-up
/// (MAN-33): its paragraphs that may change, last first, with their line
/// counts and first words.
#[derive(Debug, Clone, PartialEq)]
pub struct Remaining {
    pub heading: BlockId,
    pub title: String,
    pub lines_on_last_page: usize,
    pub paragraphs: Vec<(BlockId, usize, String)>,
}

/// Chapters of `doc` that still end with a runt.
pub fn remaining(
    doc: &Document,
    book: &FontBook,
    fonts: &Fonts,
    opts: &FlowOptions,
) -> Vec<Remaining> {
    let r = layout(doc, book, fonts, &mut LayoutCache::default(), opts);
    let todo = runts(doc, &r);
    let mut lines: HashMap<BlockId, Vec<usize>> = HashMap::new();
    for l in &r.lines {
        lines.entry(l.block).or_default().push(l.page);
    }
    let mut out = Vec::new();
    for (head, blocks) in chapters(doc).into_iter().filter(|(h, _)| todo.contains(h)) {
        let last = blocks
            .iter()
            .flat_map(|b| lines.get(b).cloned().unwrap_or_default())
            .max()
            .unwrap_or(0);
        let on_last = blocks
            .iter()
            .flat_map(|b| lines.get(b).cloned().unwrap_or_default())
            .filter(|p| *p == last)
            .count();
        let paragraphs = blocks
            .iter()
            .rev()
            .filter_map(|id| {
                let b = doc.block(*id)?;
                let plain = b.role == Role::Paragraph
                    && !b.hidden
                    && (pm_model::stylepack::is_body_like(b.style.as_deref())
                        || matches!(b.style.as_deref(), Some(TIGHT) | Some(LOOSE)));
                plain.then(|| {
                    let words: String = b
                        .text()
                        .split_whitespace()
                        .take(6)
                        .collect::<Vec<_>>()
                        .join(" ");
                    (*id, lines.get(id).map_or(0, Vec::len), words)
                })
            })
            .take(12)
            .collect();
        out.push(Remaining {
            heading: head,
            title: doc.block(head).map(|b| b.text()).unwrap_or_default(),
            lines_on_last_page: on_last,
            paragraphs,
        });
    }
    out
}

/// Set paragraphs one line tighter (`-1`) or looser (`+1`) through the
/// visible "Body tight" / "Body loose" styles (added when missing).
pub fn fixes_command(doc: &Document, fixes: &[(BlockId, i8)]) -> Command {
    let mut cmds = Vec::new();
    let mut styles = doc.styles.clone();
    let mut add = |name: &str, looseness: i8, tracking: f32| {
        if styles.named(name).is_none() {
            let mut st = styles.body.clone();
            st.tracking = (st.tracking + tracking).clamp(-40.0, 40.0);
            st.looseness = looseness;
            styles.custom.push(NamedStyle {
                name: name.into(),
                based_on: None,
                next: None,
                style: st,
            });
        }
    };
    add(TIGHT, -1, TIGHT_TRACKING);
    add(LOOSE, 1, 5.0);
    if styles != doc.styles {
        cmds.push(Command::SetStyles(Box::new(styles)));
    }
    for (id, d) in fixes {
        let style = match d {
            d if *d < 0 => Some(TIGHT.to_string()),
            d if *d > 0 => Some(LOOSE.to_string()),
            _ => None,
        };
        cmds.push(Command::SetBlockStyle { block: *id, style });
    }
    Command::Batch(cmds)
}

/// How many chapters end with a runt.
pub fn runt_count(doc: &Document, book: &FontBook, fonts: &Fonts, opts: &FlowOptions) -> usize {
    let r = layout(doc, book, fonts, &mut LayoutCache::default(), opts);
    runts(doc, &r).len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_model::doc::{Run, StyleSheet};
    use pm_model::page::{find_preset, PageSetup};
    use pm_model::units::Pt;

    const WORDS: &str = "The harbour lay quiet under the lamp while the keeper climbed the long stair, counting the steps as her mother had taught her, and the wind came in off the sea.";

    /// A chapter whose length leaves a runt for some paragraph count.
    fn doc_with_runt() -> Option<Document> {
        let mut book = FontBook::default();
        let fonts = pm_text::font::load_bundled(&mut book).unwrap();
        for extra in 0..40 {
            let mut st = StyleSheet::book(Pt(10.0));
            st.headings[0].break_before = true;
            let mut d = Document::new(PageSetup::for_preset(&find_preset("A6").unwrap()), st);
            let s = d.add_story();
            for c in 0..2 {
                d.push_block(
                    s,
                    Role::Heading(1),
                    vec![Run::plain(format!("Chapter {c}"))],
                );
                let words: Vec<&str> = WORDS.split(' ').collect();
                for i in 0..(8 + extra) {
                    // Varied lengths and starting words, like real prose.
                    let n = 25 + (i * 17 + c * 5) % 40;
                    let t: Vec<&str> = (0..n).map(|k| words[(i * 7 + k) % words.len()]).collect();
                    d.push_block(s, Role::Paragraph, vec![Run::plain(t.join(" "))]);
                }
            }
            d.assign_ids();
            let r = layout(
                &d,
                &book,
                &fonts,
                &mut LayoutCache::default(),
                &FlowOptions::default(),
            );
            if runts(&d, &r).len() == 2 {
                return Some(d);
            }
        }
        None
    }

    #[test]
    fn runt_chapter_endings_are_pulled_back() {
        let mut book = FontBook::default();
        let fonts = pm_text::font::load_bundled(&mut book).unwrap();
        let mut d = doc_with_runt().expect("a document with runt chapter endings");
        let before: Vec<String> = d.stories[0].blocks.iter().map(|b| b.text()).collect();
        let (cmd, p) = polish(&d, &book, &fonts, &FlowOptions::default(), 4);
        assert_eq!(p.found, 2);
        assert!(p.fixed >= 1, "{p:?}");
        assert!(p.paragraphs >= 2);
        let inv = cmd.apply(&mut d).unwrap();
        let after: Vec<String> = d.stories[0].blocks.iter().map(|b| b.text()).collect();
        assert_eq!(before, after, "text unchanged");
        let r = layout(
            &d,
            &book,
            &fonts,
            &mut LayoutCache::default(),
            &FlowOptions::default(),
        );
        assert_eq!(runts(&d, &r).len(), 2 - p.fixed);
        assert!(!p.lines().is_empty());
        inv.apply(&mut d).unwrap();
        assert!(d.stories[0].blocks.iter().all(|b| b.style.is_none()));
    }

    #[test]
    fn remaining_runts_are_described_and_fixes_apply() {
        let mut book = FontBook::default();
        let fonts = pm_text::font::load_bundled(&mut book).unwrap();
        let mut d = doc_with_runt().expect("a document with runt chapter endings");
        let opts = FlowOptions::default();
        let rest = remaining(&d, &book, &fonts, &opts);
        assert_eq!(rest.len(), 2);
        assert_eq!(runt_count(&d, &book, &fonts, &opts), 2);
        let r = &rest[0];
        assert!(r.lines_on_last_page <= RUNT_LINES && r.lines_on_last_page > 0);
        assert!(r.title.starts_with("Chapter"));
        assert!(!r.paragraphs.is_empty() && r.paragraphs[0].1 > 0);
        let fixes: Vec<(BlockId, i8)> = vec![(r.paragraphs[0].0, 1), (r.paragraphs[1].0, -1)];
        let before: Vec<String> = d.stories[0].blocks.iter().map(|b| b.text()).collect();
        fixes_command(&d, &fixes).apply(&mut d).unwrap();
        assert_eq!(
            d.block(r.paragraphs[0].0).unwrap().style.as_deref(),
            Some(LOOSE)
        );
        assert_eq!(
            d.block(r.paragraphs[1].0).unwrap().style.as_deref(),
            Some(TIGHT)
        );
        assert_eq!(d.styles.named(LOOSE).unwrap().looseness, 1);
        let after: Vec<String> = d.stories[0].blocks.iter().map(|b| b.text()).collect();
        assert_eq!(before, after);
    }
}
