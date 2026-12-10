//! Command-based editing (architecture §3.4, UI-10, AI-01).
//!
//! Every change to a document is a [`Command`]. Applying a command returns its
//! inverse, so undo/redo is exact and unlimited. The UI, the undo stack and the
//! AI assistant all go through the same commands.

use serde::{Deserialize, Serialize};

use crate::doc::{Block, BlockId, Document, Meta, Role, Run, Story, StoryId, StyleSheet};
use crate::items::{ItemId, PageItem};
use crate::page::PageSetup;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Command {
    SetRole {
        block: BlockId,
        role: Role,
    },
    SetRuns {
        block: BlockId,
        runs: Vec<Run>,
    },
    /// Apply a named paragraph style to a block (`None` = role default).
    SetBlockStyle {
        block: BlockId,
        style: Option<String>,
    },
    /// Replace a block wholesale (same ID).
    ReplaceBlock {
        block: Box<Block>,
    },
    /// Insert a block into a story at an index (clamped to the story length).
    Insert {
        story: StoryId,
        index: usize,
        block: Box<Block>,
    },
    Delete {
        block: BlockId,
    },
    /// Move a block to a new index within its story.
    Move {
        block: BlockId,
        to: usize,
    },
    SetSetup(Box<PageSetup>),
    SetStyles(Box<StyleSheet>),
    SetMeta(Box<Meta>),
    /// Add a footnote or endnote (a zero id gets a fresh one).
    AddNote(Box<crate::doc::Note>),
    RemoveNote(crate::doc::NoteId),
    /// Scene-break ornament text.
    SetOrnament(String),
    /// Front/body/back sections (MAN-02).
    SetSections(Vec<crate::doc::Section>),
    /// Set or remove the generated table of contents.
    SetToc(Option<crate::doc::Toc>),
    /// Set or clear the manuscript autopilot state (suggestions, MAN-34).
    SetManuscript(Option<Box<crate::manuscript::ManuscriptState>>),
    /// Set every note's kind (footnotes ↔ endnotes, MAN-24); the inverse
    /// restores each note's previous kind.
    SetNoteKinds(Vec<(crate::doc::NoteId, crate::doc::NoteKind)>),
    /// Add a page item (a zero id gets a fresh one).
    AddItem(Box<PageItem>),
    RemoveItem(ItemId),
    /// Replace an item wholesale (same id): move, resize, restyle.
    SetItem(Box<PageItem>),
    /// Move an item to index `to` in the stacking order (0 = back).
    ReorderItem {
        item: ItemId,
        to: usize,
    },
    /// Add a story (for a new text frame).
    AddStory(Box<Story>),
    RemoveStory(StoryId),
    /// Several commands applied as one undo step.
    Batch(Vec<Command>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditError(pub String);

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for EditError {}

fn locate(doc: &Document, id: BlockId) -> Result<(usize, usize), EditError> {
    for (si, s) in doc.stories.iter().enumerate() {
        if let Some(bi) = s.blocks.iter().position(|b| b.id == id) {
            return Ok((si, bi));
        }
    }
    Err(EditError(format!("no block with id {}", id.0)))
}

impl Command {
    /// Apply to `doc` and return the inverse command. On error the document is
    /// unchanged (a failing batch rolls back the commands it already applied).
    pub fn apply(self, doc: &mut Document) -> Result<Command, EditError> {
        Ok(match self {
            Command::SetRole { block, role } => {
                let (si, bi) = locate(doc, block)?;
                let b = &mut doc.stories[si].blocks[bi];
                let old = std::mem::replace(&mut b.role, role);
                Command::SetRole { block, role: old }
            }
            Command::SetRuns { block, runs } => {
                let (si, bi) = locate(doc, block)?;
                let b = &mut doc.stories[si].blocks[bi];
                let old = std::mem::replace(&mut b.runs, runs);
                Command::SetRuns { block, runs: old }
            }
            Command::SetBlockStyle { block, style } => {
                let (si, bi) = locate(doc, block)?;
                let b = &mut doc.stories[si].blocks[bi];
                let old = std::mem::replace(&mut b.style, style);
                Command::SetBlockStyle { block, style: old }
            }
            Command::ReplaceBlock { block } => {
                let (si, bi) = locate(doc, block.id)?;
                let old = std::mem::replace(&mut doc.stories[si].blocks[bi], *block);
                Command::ReplaceBlock {
                    block: Box::new(old),
                }
            }
            Command::Insert {
                story,
                index,
                mut block,
            } => {
                if block.id.0 == 0 {
                    block.id = BlockId(doc.fresh());
                } else if locate(doc, block.id).is_ok() {
                    return Err(EditError(format!("block {} already exists", block.id.0)));
                }
                doc.reserve(block.id.0);
                let id = block.id;
                let s = doc
                    .stories
                    .iter_mut()
                    .find(|s| s.id == story)
                    .ok_or_else(|| EditError(format!("no story with id {}", story.0)))?;
                let index = index.min(s.blocks.len());
                s.blocks.insert(index, *block);
                Command::Delete { block: id }
            }
            Command::Delete { block } => {
                let (si, bi) = locate(doc, block)?;
                let story = doc.stories[si].id;
                let old = doc.stories[si].blocks.remove(bi);
                Command::Insert {
                    story,
                    index: bi,
                    block: Box::new(old),
                }
            }
            Command::Move { block, to } => {
                let (si, bi) = locate(doc, block)?;
                let blocks = &mut doc.stories[si].blocks;
                let b = blocks.remove(bi);
                let to = to.min(blocks.len());
                blocks.insert(to, b);
                Command::Move { block, to: bi }
            }
            Command::SetSetup(setup) => {
                Command::SetSetup(Box::new(std::mem::replace(&mut doc.setup, *setup)))
            }
            Command::SetStyles(styles) => {
                Command::SetStyles(Box::new(std::mem::replace(&mut doc.styles, *styles)))
            }
            Command::SetMeta(meta) => {
                Command::SetMeta(Box::new(std::mem::replace(&mut doc.meta, *meta)))
            }
            Command::AddNote(mut note) => {
                if note.id.0 == 0 {
                    note.id = crate::doc::NoteId(doc.fresh());
                }
                doc.reserve(note.id.0);
                for b in &mut note.blocks {
                    if b.id.0 == 0 {
                        b.id = BlockId(doc.fresh());
                    }
                    doc.reserve(b.id.0);
                }
                let id = note.id;
                doc.notes.push(*note);
                Command::RemoveNote(id)
            }
            Command::RemoveNote(id) => {
                let i = doc
                    .notes
                    .iter()
                    .position(|n| n.id == id)
                    .ok_or_else(|| EditError(format!("no note with id {}", id.0)))?;
                Command::AddNote(Box::new(doc.notes.remove(i)))
            }
            Command::SetOrnament(s) => {
                Command::SetOrnament(std::mem::replace(&mut doc.scene_break, s))
            }
            Command::SetSections(s) => {
                Command::SetSections(std::mem::replace(&mut doc.sections, s))
            }
            Command::SetToc(t) => Command::SetToc(std::mem::replace(&mut doc.toc, t)),
            Command::SetManuscript(m) => {
                Command::SetManuscript(std::mem::replace(&mut doc.manuscript, m))
            }
            Command::SetNoteKinds(kinds) => {
                let mut old = Vec::with_capacity(kinds.len());
                for (id, k) in kinds {
                    if let Some(n) = doc.notes.iter_mut().find(|n| n.id == id) {
                        old.push((id, n.kind));
                        n.kind = k;
                    }
                }
                Command::SetNoteKinds(old)
            }
            Command::AddItem(mut item) => {
                if item.id.0 == 0 {
                    item.id = ItemId(doc.fresh());
                } else if doc.items.iter().any(|i| i.id == item.id) {
                    return Err(EditError(format!("item {} already exists", item.id.0)));
                }
                let id = item.id;
                doc.items.push(*item);
                Command::RemoveItem(id)
            }
            Command::RemoveItem(id) => {
                let i = doc
                    .items
                    .iter()
                    .position(|x| x.id == id)
                    .ok_or_else(|| EditError(format!("no item with id {}", id.0)))?;
                Command::AddItem(Box::new(doc.items.remove(i)))
            }
            Command::SetItem(item) => {
                let slot = doc
                    .items
                    .iter_mut()
                    .find(|x| x.id == item.id)
                    .ok_or_else(|| EditError(format!("no item with id {}", item.id.0)))?;
                Command::SetItem(Box::new(std::mem::replace(slot, *item)))
            }
            Command::ReorderItem { item, to } => {
                let i = doc
                    .items
                    .iter()
                    .position(|x| x.id == item)
                    .ok_or_else(|| EditError(format!("no item with id {}", item.0)))?;
                let it = doc.items.remove(i);
                let to = to.min(doc.items.len());
                doc.items.insert(to, it);
                Command::ReorderItem { item, to: i }
            }
            Command::AddStory(mut story) => {
                if story.id.0 == 0 {
                    story.id = StoryId(doc.fresh());
                }
                for b in &mut story.blocks {
                    if b.id.0 == 0 {
                        b.id = BlockId(doc.fresh());
                    }
                }
                let id = story.id;
                doc.stories.push(*story);
                Command::RemoveStory(id)
            }
            Command::RemoveStory(id) => {
                let i = doc
                    .stories
                    .iter()
                    .position(|s| s.id == id)
                    .ok_or_else(|| EditError(format!("no story with id {}", id.0)))?;
                if i == 0 {
                    return Err(EditError("the main story cannot be removed".into()));
                }
                Command::AddStory(Box::new(doc.stories.remove(i)))
            }
            Command::Batch(cmds) => {
                let mut inverses = Vec::with_capacity(cmds.len());
                for c in cmds {
                    match c.apply(doc) {
                        Ok(inv) => inverses.push(inv),
                        Err(e) => {
                            for inv in inverses.into_iter().rev() {
                                let _ = inv.apply(doc);
                            }
                            return Err(e);
                        }
                    }
                }
                inverses.reverse();
                Command::Batch(inverses)
            }
        })
    }
}

/// One entry in the history panel.
#[derive(Debug, Clone)]
pub struct Step {
    pub label: String,
    inverse: Command,
}

/// Unlimited undo/redo (UI-10).
#[derive(Debug, Clone, Default)]
pub struct History {
    undo: Vec<Step>,
    redo: Vec<(String, Command)>,
    open_group: Option<String>,
}

impl History {
    /// Apply a command as one undo step labelled `label`.
    pub fn apply(
        &mut self,
        doc: &mut Document,
        label: impl Into<String>,
        cmd: Command,
    ) -> Result<(), EditError> {
        let inverse = cmd.apply(doc)?;
        self.undo.push(Step {
            label: label.into(),
            inverse,
        });
        self.redo.clear();
        self.open_group = None;
        Ok(())
    }

    /// Apply a command, merging it into the previous step when that step has the
    /// same `group` key (dragging a slider, typing in a field): undo then returns
    /// to the state before the first change of the group.
    pub fn apply_grouped(
        &mut self,
        doc: &mut Document,
        label: impl Into<String>,
        group: &str,
        cmd: Command,
    ) -> Result<(), EditError> {
        let inverse = cmd.apply(doc)?;
        let same = self.open_group.as_deref() == Some(group) && !self.undo.is_empty();
        if same {
            // Keep the older inverse: it restores the state before the group.
            let prev = self.undo.pop().expect("non-empty");
            self.undo.push(Step {
                label: prev.label,
                inverse: Command::Batch(vec![inverse, prev.inverse]),
            });
        } else {
            self.undo.push(Step {
                label: label.into(),
                inverse,
            });
        }
        self.redo.clear();
        self.open_group = Some(group.to_string());
        Ok(())
    }

    /// End the current group so the next grouped edit starts a new step.
    pub fn close_group(&mut self) {
        self.open_group = None;
    }

    pub fn undo(&mut self, doc: &mut Document) -> Option<String> {
        self.open_group = None;
        let step = self.undo.pop()?;
        match step.inverse.apply(doc) {
            Ok(redo) => {
                self.redo.push((step.label.clone(), redo));
                Some(step.label)
            }
            Err(_) => None,
        }
    }

    pub fn redo(&mut self, doc: &mut Document) -> Option<String> {
        self.open_group = None;
        let (label, cmd) = self.redo.pop()?;
        match cmd.apply(doc) {
            Ok(inverse) => {
                self.undo.push(Step {
                    label: label.clone(),
                    inverse,
                });
                Some(label)
            }
            Err(_) => None,
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Labels of the undo steps, oldest first.
    pub fn labels(&self) -> impl Iterator<Item = &str> {
        self.undo.iter().map(|s| s.label.as_str())
    }

    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

/// Apply `f` to the characters `start..end` (byte offsets into the block's plain
/// text), splitting runs at the boundaries and merging identical neighbours.
pub fn format_range(runs: &[Run], start: usize, end: usize, f: impl Fn(&mut Run)) -> Vec<Run> {
    let (start, end) = (start.min(end), start.max(end));
    let mut out: Vec<Run> = Vec::with_capacity(runs.len() + 2);
    let mut pos = 0usize;
    for r in runs {
        let (s, e) = (pos, pos + r.text.len());
        pos = e;
        if r.text.is_empty() || e <= start || s >= end {
            out.push(r.clone());
            continue;
        }
        let a = start.clamp(s, e) - s;
        let b = end.clamp(s, e) - s;
        let (a, b) = (floor_boundary(&r.text, a), floor_boundary(&r.text, b));
        if a > 0 {
            out.push(Run {
                text: r.text[..a].to_string(),
                ..r.clone()
            });
        }
        let mut mid = Run {
            text: r.text[a..b].to_string(),
            ..r.clone()
        };
        f(&mut mid);
        out.push(mid);
        if b < r.text.len() {
            out.push(Run {
                text: r.text[b..].to_string(),
                ..r.clone()
            });
        }
    }
    merge_runs(out)
}

fn floor_boundary(s: &str, mut i: usize) -> usize {
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Merge neighbouring runs with identical formatting; drop empty text runs.
pub fn merge_runs(runs: Vec<Run>) -> Vec<Run> {
    let mut merged: Vec<Run> = Vec::with_capacity(runs.len());
    for r in runs {
        if r.text.is_empty() && r.note.is_none() {
            continue;
        }
        match merged.last_mut() {
            Some(l)
                if r.note.is_none()
                    && l.note.is_none()
                    && l.emphasis == r.emphasis
                    && l.link == r.link
                    && l.char_style == r.char_style =>
            {
                l.text.push_str(&r.text)
            }
            _ => merged.push(r),
        }
    }
    merged
}

/// True if every character in `start..end` satisfies `pred` (for toggle buttons).
pub fn range_all(runs: &[Run], start: usize, end: usize, pred: impl Fn(&Run) -> bool) -> bool {
    let (start, end) = (start.min(end), start.max(end));
    let mut pos = 0usize;
    let mut any = false;
    for r in runs {
        let (s, e) = (pos, pos + r.text.len());
        pos = e;
        if r.text.is_empty() || e <= start || s >= end {
            continue;
        }
        any = true;
        if !pred(r) {
            return false;
        }
    }
    any
}

/// Replace the plain text of `runs` with `new_text`, keeping formatting outside
/// the edited region: the common prefix and suffix keep their runs, and the
/// changed middle takes the formatting of the run where the edit starts. Note
/// reference runs (no text) are kept where they were.
pub fn replace_text(runs: &[Run], new_text: &str) -> Vec<Run> {
    let old: String = runs.iter().map(|r| r.text.as_str()).collect();
    if old == new_text {
        return runs.to_vec();
    }
    if runs.is_empty() {
        return vec![Run::plain(new_text)];
    }
    let ob = old.as_bytes();
    let nb = new_text.as_bytes();
    let mut pre = ob.iter().zip(nb).take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(pre) || !new_text.is_char_boundary(pre) {
        pre -= 1;
    }
    let max_suf = (ob.len() - pre).min(nb.len() - pre);
    let mut suf = ob
        .iter()
        .rev()
        .zip(nb.iter().rev())
        .take(max_suf)
        .take_while(|(a, b)| a == b)
        .count();
    while !old.is_char_boundary(ob.len() - suf) || !new_text.is_char_boundary(nb.len() - suf) {
        suf -= 1;
    }
    let (del_start, del_end) = (pre, ob.len() - suf);
    let inserted = &new_text[pre..nb.len() - suf];

    let mut out: Vec<Run> = Vec::with_capacity(runs.len() + 1);
    let mut pos = 0usize;
    let mut inserted_done = false;
    for r in runs {
        let (s, e) = (pos, pos + r.text.len());
        pos = e;
        if r.text.is_empty() {
            out.push(r.clone());
            continue;
        }
        let keep_left = &r.text[..del_start.clamp(s, e) - s];
        let keep_right = &r.text[del_end.clamp(s, e) - s..];
        let mut text = String::from(keep_left);
        if !inserted_done && del_start >= s && del_start <= e {
            text.push_str(inserted);
            inserted_done = true;
        }
        text.push_str(keep_right);
        if !text.is_empty() {
            out.push(Run { text, ..r.clone() });
        }
    }
    if !inserted_done && !inserted.is_empty() {
        out.push(Run::plain(inserted));
    }
    // Merge neighbours that ended up with identical formatting.
    let mut merged: Vec<Run> = Vec::with_capacity(out.len());
    for r in out {
        match merged.last_mut() {
            Some(l)
                if !r.text.is_empty()
                    && !l.text.is_empty()
                    && l.emphasis == r.emphasis
                    && l.link == r.link
                    && l.note.is_none()
                    && r.note.is_none()
                    && l.char_style == r.char_style =>
            {
                l.text.push_str(&r.text)
            }
            _ => merged.push(r),
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{Document, Run, StyleSheet};
    use crate::page::{find_preset, PageSetup};
    use crate::units::Pt;

    fn doc() -> (Document, StoryId, BlockId, BlockId) {
        let mut d = Document::new(
            PageSetup::for_preset(&find_preset("A5").unwrap()),
            StyleSheet::book(Pt(10.0)),
        );
        let s = d.add_story();
        let a = d.push_block(s, Role::Paragraph, vec![Run::plain("a")]);
        let b = d.push_block(s, Role::Paragraph, vec![Run::plain("b")]);
        (d, s, a, b)
    }

    #[test]
    fn undo_redo_restores_exactly() {
        let (mut d, s, a, b) = doc();
        let orig = d.clone();
        let mut h = History::default();
        h.apply(
            &mut d,
            "Make heading",
            Command::SetRole {
                block: a,
                role: Role::Heading(1),
            },
        )
        .unwrap();
        h.apply(&mut d, "Delete", Command::Delete { block: b })
            .unwrap();
        h.apply(
            &mut d,
            "Insert",
            Command::Insert {
                story: s,
                index: 0,
                block: Box::new(Block::new(
                    BlockId(0),
                    Role::Paragraph,
                    vec![Run::plain("z")],
                )),
            },
        )
        .unwrap();
        assert_eq!(d.stories[0].blocks.len(), 2);
        let after = d.clone();
        while h.undo(&mut d).is_some() {}
        assert_eq!(d, orig.clone_with_next_id(&d));
        while h.redo(&mut d).is_some() {}
        assert_eq!(d.stories, after.stories);
    }

    #[test]
    fn grouped_edits_undo_as_one_step() {
        let (mut d, _, _, _) = doc();
        let orig = d.setup.clone();
        let mut h = History::default();
        for cols in 2..6 {
            let mut s = d.setup.clone();
            s.columns = cols;
            h.apply_grouped(&mut d, "Columns", "cols", Command::SetSetup(Box::new(s)))
                .unwrap();
        }
        assert_eq!(d.setup.columns, 5);
        assert_eq!(h.labels().count(), 1);
        h.undo(&mut d);
        assert_eq!(d.setup, orig);
        h.redo(&mut d);
        assert_eq!(d.setup.columns, 5);
    }

    #[test]
    fn replace_text_keeps_formatting_outside_the_edit() {
        let mut b = Run::plain("bold");
        b.emphasis.bold = true;
        let runs = vec![Run::plain("A "), b, Run::plain(" word.")];
        let out = replace_text(&runs, "A bold new word.");
        assert_eq!(
            out.iter().map(|r| r.text.as_str()).collect::<String>(),
            "A bold new word."
        );
        assert_eq!(out[1].text, "bold");
        assert!(out[1].emphasis.bold);
        let out = replace_text(&runs, "A bolder word.");
        assert_eq!(out[1].text, "bolder");
        assert!(out[1].emphasis.bold);
        let out = replace_text(&runs, "Nothing");
        assert_eq!(
            out.iter().map(|r| r.text.as_str()).collect::<String>(),
            "Nothing"
        );
        let out = replace_text(&[Run::plain("héllo")], "hélló");
        assert_eq!(out[0].text, "hélló");
    }

    #[test]
    fn format_range_splits_and_merges() {
        let runs = vec![Run::plain("Hello brave world")];
        let out = format_range(&runs, 6, 11, |r| r.emphasis.bold = true);
        assert_eq!(out.len(), 3);
        assert_eq!(out[1].text, "brave");
        assert!(out[1].emphasis.bold);
        assert!(range_all(&out, 6, 11, |r| r.emphasis.bold));
        assert!(!range_all(&out, 0, 11, |r| r.emphasis.bold));
        let back = format_range(&out, 6, 11, |r| r.emphasis.bold = false);
        assert_eq!(back, runs);
    }

    #[test]
    fn failing_batch_rolls_back() {
        let (mut d, _, a, _) = doc();
        let orig = d.clone();
        let r = Command::Batch(vec![
            Command::SetRole {
                block: a,
                role: Role::Heading(2),
            },
            Command::Delete {
                block: BlockId(999),
            },
        ])
        .apply(&mut d);
        assert!(r.is_err());
        assert_eq!(d, orig);
    }

    impl Document {
        /// Test helper: compare ignoring the ID counter (inserting consumes IDs).
        fn clone_with_next_id(&self, other: &Document) -> Document {
            let mut c = self.clone();
            c.sync_next_id(other);
            c
        }
    }
}

/// Make every note a footnote or every note an endnote (MAN-24).
pub fn all_notes_as(doc: &crate::doc::Document, kind: crate::doc::NoteKind) -> Command {
    Command::SetNoteKinds(doc.notes.iter().map(|n| (n.id, kind)).collect())
}

#[cfg(test)]
mod note_kind_tests {
    use super::*;
    use crate::doc::{Document, NoteKind, Role, Run, StyleSheet};
    use crate::page::{find_preset, PageSetup};
    use crate::units::Pt;

    #[test]
    fn notes_switch_and_undo() {
        let mut d = Document::new(
            PageSetup::for_preset(&find_preset("A5").unwrap()),
            StyleSheet::book(Pt(10.0)),
        );
        let s = d.add_story();
        let a = d.add_note(
            NoteKind::Footnote,
            vec![crate::doc::Block::new(
                crate::doc::BlockId(0),
                Role::Paragraph,
                vec![Run::plain("One.")],
            )],
        );
        let b = d.add_note(
            NoteKind::Endnote,
            vec![crate::doc::Block::new(
                crate::doc::BlockId(0),
                Role::Paragraph,
                vec![Run::plain("Two.")],
            )],
        );
        d.push_block(
            s,
            Role::Paragraph,
            vec![Run::plain("x"), Run::note_ref(a), Run::note_ref(b)],
        );
        let inv = all_notes_as(&d, NoteKind::Endnote).apply(&mut d).unwrap();
        assert!(d.notes.iter().all(|n| n.kind == NoteKind::Endnote));
        inv.apply(&mut d).unwrap();
        assert_eq!(d.notes[0].kind, NoteKind::Footnote);
        assert_eq!(d.notes[1].kind, NoteKind::Endnote);
    }
}
