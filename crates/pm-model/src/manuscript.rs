//! Manuscript state kept in the document (MAN-34, MAN-51, MAN-52): the house
//! style last applied and every suggestion the rules or the AI made, with the
//! user's decision. Accepted suggestions survive re-typesetting; turned-off
//! ones are not made again.
//!
//! A suggestion only ever points at text (a block and a stretch of it); the
//! author's words change only when the user accepts a consistency fix.

use serde::{Deserialize, Serialize};

use crate::doc::{Block, BlockId, Document, Note, NoteId, NoteKind, Role, Run};
use crate::edit::Command;
use crate::stylepack::StylePack;

/// What the user decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Status {
    /// Waiting for review (glosses, consistency fixes).
    #[default]
    Pending,
    /// In effect.
    Accepted,
    /// Turned off or skipped; not suggested again.
    Rejected,
}

/// Who made the suggestion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Source {
    #[default]
    Rules,
    Ai,
}

/// Where an accepted gloss goes (MAN-14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Placement {
    #[default]
    Footnote,
    Endnote,
    /// An entry in the generated glossary at the back of the book.
    Glossary,
}

impl Placement {
    pub const ALL: [Placement; 3] = [Placement::Footnote, Placement::Endnote, Placement::Glossary];

    pub fn label(self) -> &'static str {
        match self {
            Placement::Footnote => "Footnote",
            Placement::Endnote => "Endnote",
            Placement::Glossary => "Glossary",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SuggestionKind {
    /// A character style on a stretch of text ("Foreign", "Title"…);
    /// `start` is a byte-offset hint, `text` the exact words.
    Inline {
        style: String,
        start: usize,
        text: String,
    },
    /// A paragraph style for the whole block ("Dialogue", "Verse"…).
    Block { style: String },
    /// A short explanation of `term`; `at` is the offset hint just after it.
    Gloss {
        term: String,
        at: usize,
        definition: String,
        placement: Placement,
        /// The note made when accepted as a footnote or endnote.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<NoteId>,
    },
    /// One word, name or number written several ways (most frequent first);
    /// `what` says how ("spelling", "names"…), `keep` is the chosen form.
    Variant {
        what: String,
        forms: Vec<(String, usize)>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        keep: Option<String>,
    },
    /// A note to the editor: the whole block is kept out of print.
    Marker { text: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    pub id: u32,
    /// The block it is about (the first occurrence, for variants).
    pub block: BlockId,
    pub kind: SuggestionKind,
    pub status: Status,
    #[serde(default)]
    pub source: Source,
}

impl Suggestion {
    /// Group name for the report ("Foreign", "Dialogue", "Glosses"…).
    pub fn group(&self) -> String {
        match &self.kind {
            SuggestionKind::Inline { style, .. } | SuggestionKind::Block { style } => style.clone(),
            SuggestionKind::Gloss { .. } => "Glosses".into(),
            SuggestionKind::Variant { .. } => "Written more than one way".into(),
            SuggestionKind::Marker { .. } => "Notes to the editor".into(),
        }
    }

    /// One line describing the item.
    pub fn label(&self) -> String {
        match &self.kind {
            SuggestionKind::Inline { text, .. } => text.clone(),
            SuggestionKind::Block { .. } => String::new(),
            SuggestionKind::Gloss {
                term, definition, ..
            } => format!("{term}: {definition}"),
            SuggestionKind::Variant { what, forms, .. } => format!(
                "{} ({what})",
                forms
                    .iter()
                    .map(|(f, n)| format!("\u{201c}{f}\u{201d} \u{d7}{n}"))
                    .collect::<Vec<_>>()
                    .join(" / ")
            ),
            SuggestionKind::Marker { text } => text.clone(),
        }
    }

    /// Accepting changes words (a consistency fix) or adds text (a gloss),
    /// so it waits for the user instead of being applied straight away.
    pub fn needs_review(&self) -> bool {
        matches!(
            self.kind,
            SuggestionKind::Gloss { .. } | SuggestionKind::Variant { .. }
        )
    }
}

/// Everything the manuscript autopilot remembers about a document.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ManuscriptState {
    /// The house style last applied (with the chosen trim), for re-typesetting.
    pub pack: Option<StylePack>,
    pub smart_quotes: bool,
    /// A generated table of contents was asked for.
    pub contents: bool,
    pub suggestions: Vec<Suggestion>,
    pub next_id: u32,
}

impl ManuscriptState {
    /// Add a suggestion unless the same one is already known (whatever its
    /// status). Returns its id.
    pub fn add(
        &mut self,
        block: BlockId,
        kind: SuggestionKind,
        status: Status,
        source: Source,
    ) -> u32 {
        if let Some(s) = self
            .suggestions
            .iter()
            .find(|s| s.block == block && same(&s.kind, &kind))
        {
            return s.id;
        }
        self.next_id += 1;
        let id = self.next_id;
        self.suggestions.push(Suggestion {
            id,
            block,
            kind,
            status,
            source,
        });
        id
    }

    pub fn get(&self, id: u32) -> Option<&Suggestion> {
        self.suggestions.iter().find(|s| s.id == id)
    }

    pub fn get_mut(&mut self, id: u32) -> Option<&mut Suggestion> {
        self.suggestions.iter_mut().find(|s| s.id == id)
    }

    /// Suggestions still waiting for a decision.
    pub fn pending(&self) -> impl Iterator<Item = &Suggestion> {
        self.suggestions
            .iter()
            .filter(|s| s.status == Status::Pending)
    }

    /// Groups in first-seen order with (accepted, total) counts.
    pub fn groups(&self) -> Vec<(String, usize, usize)> {
        let mut out: Vec<(String, usize, usize)> = Vec::new();
        for s in &self.suggestions {
            let g = s.group();
            let on = usize::from(s.status == Status::Accepted);
            match out.iter_mut().find(|(n, _, _)| *n == g) {
                Some(x) => {
                    x.1 += on;
                    x.2 += 1;
                }
                None => out.push((g, on, 1)),
            }
        }
        out
    }
}

/// The same suggestion (ignoring decisions and offsets that drift with edits).
fn same(a: &SuggestionKind, b: &SuggestionKind) -> bool {
    use SuggestionKind::*;
    match (a, b) {
        (
            Inline {
                style: s1,
                text: t1,
                ..
            },
            Inline {
                style: s2,
                text: t2,
                ..
            },
        ) => s1 == s2 && t1 == t2,
        (Block { style: a }, Block { style: b }) => a == b,
        (Gloss { term: a, .. }, Gloss { term: b, .. }) => a.to_lowercase() == b.to_lowercase(),
        (Variant { forms: a, .. }, Variant { forms: b, .. }) => {
            let key = |v: &Vec<(String, usize)>| {
                let mut k: Vec<String> = v.iter().map(|(f, _)| f.to_lowercase()).collect();
                k.sort();
                k
            };
            key(a) == key(b)
        }
        (Marker { .. }, Marker { .. }) => true,
        _ => false,
    }
}

/// The occurrence of `needle` in `text` closest to byte offset `hint`.
pub fn find_near(text: &str, needle: &str, hint: usize) -> Option<usize> {
    if needle.is_empty() {
        return None;
    }
    text.match_indices(needle)
        .map(|(i, _)| i)
        .min_by_key(|i| i.abs_diff(hint))
}

/// Split `runs` at byte offset `at` and insert `run` there.
pub fn insert_run(runs: &[Run], at: usize, run: Run) -> Vec<Run> {
    let mut out = Vec::with_capacity(runs.len() + 2);
    let mut pos = 0;
    let mut done = false;
    for r in runs {
        let end = pos + r.text.len();
        if !done && at >= pos && at <= end && r.note.is_none() {
            let k = at - pos;
            if r.text.is_char_boundary(k) {
                if k > 0 {
                    let mut a = r.clone();
                    a.text = r.text[..k].to_string();
                    out.push(a);
                }
                out.push(run.clone());
                if k < r.text.len() {
                    let mut b = r.clone();
                    b.text = r.text[k..].to_string();
                    out.push(b);
                }
                done = true;
                pos = end;
                continue;
            }
        }
        out.push(r.clone());
        pos = end;
    }
    if !done {
        out.push(run);
    }
    out
}

/// A gloss as a footnote or endnote: the note with the definition and its
/// reference just after the term (found nearest to `at`), as one command.
/// Returns the command and the new note's id.
pub fn gloss_note_command(
    doc: &Document,
    block: BlockId,
    term: &str,
    at: usize,
    definition: &str,
    kind: NoteKind,
) -> Option<(Command, NoteId)> {
    let b = doc.block(block)?;
    let text = b.text();
    let start = find_near(&text, term, at.saturating_sub(term.len()))?;
    let at = start + term.len();
    // Ids above anything in use; AddNote keeps non-zero ids as given.
    let mut scratch = doc.clone();
    let id = NoteId(scratch.fresh());
    let block_id = BlockId(scratch.fresh());
    let note = Note {
        id,
        kind,
        blocks: vec![Block::new(
            block_id,
            Role::Paragraph,
            vec![Run::plain(definition.to_string())],
        )],
    };
    let runs = insert_run(&b.runs, at, Run::note_ref(id));
    Some((
        Command::Batch(vec![
            Command::AddNote(Box::new(note)),
            Command::SetRuns { block, runs },
        ]),
        id,
    ))
}

/// Remove a note and its reference mark (turning a gloss off).
pub fn remove_note_command(doc: &Document, note: NoteId) -> Command {
    let mut cmds = Vec::new();
    for b in doc.stories.iter().flat_map(|s| s.blocks.iter()) {
        if b.runs.iter().any(|r| r.note == Some(note)) {
            let runs: Vec<Run> = b
                .runs
                .iter()
                .filter(|r| r.note != Some(note))
                .cloned()
                .collect();
            cmds.push(Command::SetRuns { block: b.id, runs });
        }
    }
    if doc.notes.iter().any(|n| n.id == note) {
        cmds.push(Command::RemoveNote(note));
    }
    Command::Batch(cmds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::StyleSheet;
    use crate::page::{find_preset, PageSetup};
    use crate::units::Pt;

    #[test]
    fn state_dedupes_and_round_trips() {
        let mut st = ManuscriptState::default();
        let b = BlockId(7);
        let a = st.add(
            b,
            SuggestionKind::Block {
                style: "Dialogue".into(),
            },
            Status::Accepted,
            Source::Rules,
        );
        let again = st.add(
            b,
            SuggestionKind::Block {
                style: "Dialogue".into(),
            },
            Status::Pending,
            Source::Ai,
        );
        assert_eq!(a, again);
        st.add(
            b,
            SuggestionKind::Gloss {
                term: "kist".into(),
                at: 8,
                definition: "A chest.".into(),
                placement: Placement::Glossary,
                note: None,
            },
            Status::Pending,
            Source::Ai,
        );
        assert_eq!(st.suggestions.len(), 2);
        assert_eq!(st.pending().count(), 1);
        assert_eq!(
            st.groups(),
            vec![("Dialogue".into(), 1, 1), ("Glosses".into(), 0, 1)]
        );
        let json = serde_json::to_string(&st).unwrap();
        let back: ManuscriptState = serde_json::from_str(&json).unwrap();
        assert_eq!(back, st);
    }

    #[test]
    fn gloss_notes_are_added_and_removed() {
        let mut d = Document::new(
            PageSetup::for_preset(&find_preset("A5").unwrap()),
            StyleSheet::book(Pt(10.0)),
        );
        let s = d.add_story();
        let b = d.push_block(
            s,
            Role::Paragraph,
            vec![Run::plain("The kist stood by the kist.")],
        );
        let (cmd, id) =
            gloss_note_command(&d, b, "kist", 26, "A chest.", NoteKind::Endnote).unwrap();
        cmd.apply(&mut d).unwrap();
        assert_eq!(d.notes[0].kind, NoteKind::Endnote);
        let runs = &d.block(b).unwrap().runs;
        let k = runs.iter().position(|r| r.note == Some(id)).unwrap();
        assert_eq!(
            runs[k - 1].text,
            "The kist stood by the kist",
            "nearest occurrence"
        );
        remove_note_command(&d, id).apply(&mut d).unwrap();
        assert!(d.notes.is_empty());
        assert_eq!(d.block(b).unwrap().text(), "The kist stood by the kist.");
        assert!(gloss_note_command(&d, b, "absent", 0, "x", NoteKind::Footnote).is_none());
    }
}
