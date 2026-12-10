//! Manuscript suggestions (MAN-14, MAN-34, MAN-51, MAN-52): turning the
//! findings of the rules and the AI into reviewable items kept in the
//! document ([`ManuscriptState`]), accepting or rejecting them one by one or
//! all at once (each decision one undo step), and putting accepted ones back
//! after a re-typeset.
//!
//! Styling suggestions (character and paragraph styles, notes to the editor)
//! take effect when made and can be turned off; glosses and consistency
//! fixes add or change words, so they wait for the user.

use pm_model::doc::{BlockId, Document, NoteKind};
use pm_model::edit::{format_range, range_all, Command};
use pm_model::manuscript::{
    find_near, gloss_note_command, remove_note_command, ManuscriptState, Placement, Source, Status,
    Suggestion, SuggestionKind,
};
use pm_model::stylepack;

use crate::consistency::{self, Variant, VariantKind};
use crate::manuscript::Findings;

/// A new suggestion: block, what, initial status, who made it.
pub type NewSuggestion = (BlockId, SuggestionKind, Status, Source);

/// The document's manuscript state (empty when it has none).
pub fn state(doc: &Document) -> ManuscriptState {
    doc.manuscript.as_deref().cloned().unwrap_or_default()
}

/// Current byte range of an inline suggestion's text in its block.
fn inline_range(doc: &Document, s: &Suggestion) -> Option<(usize, usize)> {
    let SuggestionKind::Inline { start, text, .. } = &s.kind else {
        return None;
    };
    let t = doc.block(s.block)?.text();
    let a = find_near(&t, text, *start)?;
    Some((a, a + text.len()))
}

fn as_variant(what: &str, forms: &[(String, usize)]) -> Variant {
    Variant {
        kind: VariantKind::from_label(what).unwrap_or(VariantKind::Spelling),
        forms: forms.to_vec(),
    }
}

/// Where a suggestion sits in the text: (block, start, end) byte ranges, for
/// marks on the page and "Show me". Variants list the forms that would change.
pub fn ranges(doc: &Document, s: &Suggestion) -> Vec<(BlockId, usize, usize)> {
    match &s.kind {
        SuggestionKind::Inline { .. } => inline_range(doc, s)
            .map(|(a, e)| vec![(s.block, a, e)])
            .unwrap_or_default(),
        SuggestionKind::Gloss { term, at, .. } => doc
            .block(s.block)
            .and_then(|b| find_near(&b.text(), term, at.saturating_sub(term.len())))
            .map(|a| vec![(s.block, a, a + term.len())])
            .unwrap_or_default(),
        SuggestionKind::Variant { what, forms, keep } => {
            let v = as_variant(what, forms);
            let Some(keep) = keep.clone().or_else(|| forms.first().map(|f| f.0.clone())) else {
                return Vec::new();
            };
            consistency::occurrences(doc, &v, &keep, 200)
        }
        SuggestionKind::Block { .. } | SuggestionKind::Marker { .. } => doc
            .block(s.block)
            .map(|b| vec![(s.block, 0, b.text().len())])
            .unwrap_or_default(),
    }
}

/// Is an accepted suggestion's effect present in the document?
pub fn in_effect(doc: &Document, s: &Suggestion) -> bool {
    match &s.kind {
        SuggestionKind::Inline { style, .. } => {
            let Some((a, e)) = inline_range(doc, s) else {
                return false;
            };
            doc.block(s.block).is_some_and(|b| {
                range_all(&b.runs, a, e, |r| r.char_style.as_deref() == Some(style))
            })
        }
        SuggestionKind::Block { style } => doc
            .block(s.block)
            .is_some_and(|b| b.style.as_deref() == Some(style)),
        SuggestionKind::Marker { .. } => doc.block(s.block).is_some_and(|b| b.hidden),
        SuggestionKind::Gloss {
            term,
            placement,
            note,
            ..
        } => match placement {
            Placement::Glossary => stylepack::glossary_list(doc)
                .iter()
                .any(|(t, _)| t.eq_ignore_ascii_case(term)),
            _ => note.is_some_and(|n| doc.notes.iter().any(|x| x.id == n)),
        },
        SuggestionKind::Variant { keep, .. } => keep.is_some(),
    }
}

/// The command that turns one suggestion's effect on or off (updating the
/// suggestion's offsets, note id or chosen form). `None` when there is
/// nothing to do or the text is gone. Glossary entries are handled by the
/// caller (the glossary is regenerated once per decision).
fn effect(doc: &Document, s: &mut Suggestion, on: bool, choice: Option<&str>) -> Option<Command> {
    let block = s.block;
    match &mut s.kind {
        SuggestionKind::Inline { style, start, text } => {
            let b = doc.block(block)?;
            let t = b.text();
            let a = find_near(&t, text, *start)?;
            let e = a + text.len();
            *start = a;
            let style = style.clone();
            if on {
                let free = range_all(&b.runs, a, e, |r| {
                    (r.char_style.is_none() || r.char_style.as_deref() == Some(&style))
                        && r.link.is_none()
                        && r.note.is_none()
                        && !r.emphasis.code
                });
                if !free {
                    return None;
                }
                let runs = format_range(&b.runs, a, e, |r| r.char_style = Some(style.clone()));
                Some(Command::SetRuns { block, runs })
            } else {
                let runs = format_range(&b.runs, a, e, |r| {
                    if r.char_style.as_deref() == Some(&style) {
                        r.char_style = None;
                    }
                });
                Some(Command::SetRuns { block, runs })
            }
        }
        SuggestionKind::Block { style } => {
            let b = doc.block(block)?;
            if on && b.style.as_deref() != Some(style) {
                Some(Command::SetBlockStyle {
                    block,
                    style: Some(style.clone()),
                })
            } else if !on && b.style.as_deref() == Some(style) {
                Some(Command::SetBlockStyle { block, style: None })
            } else {
                None
            }
        }
        SuggestionKind::Marker { .. } => {
            let b = doc.block(block)?;
            if b.hidden == on {
                return None;
            }
            let mut x = b.clone();
            x.hidden = on;
            Some(Command::ReplaceBlock { block: Box::new(x) })
        }
        SuggestionKind::Gloss {
            term,
            at,
            definition,
            placement,
            note,
        } => {
            if on {
                let kind = match placement {
                    Placement::Footnote => NoteKind::Footnote,
                    Placement::Endnote => NoteKind::Endnote,
                    Placement::Glossary => return None,
                };
                let (cmd, id) = gloss_note_command(doc, block, term, *at, definition, kind)?;
                *note = Some(id);
                Some(cmd)
            } else {
                let id = note.take()?;
                Some(remove_note_command(doc, id))
            }
        }
        SuggestionKind::Variant { what, forms, keep } => {
            if !on {
                // Words already changed stay changed (Undo brings them back).
                return None;
            }
            let k = choice
                .filter(|c| forms.iter().any(|(f, _)| f == c))
                .map(str::to_string)
                .or_else(|| forms.first().map(|f| f.0.clone()))?;
            let cmd = consistency::unify(doc, &as_variant(what, forms), &k);
            *keep = Some(k);
            Some(cmd)
        }
    }
}

/// The glossary rebuilt from the accepted glossary glosses, keeping entries
/// that did not come from suggestions; removed when nothing is left.
fn glossary_for(doc: &Document, st: &ManuscriptState) -> Command {
    let ours: Vec<String> = st
        .suggestions
        .iter()
        .filter_map(|s| match &s.kind {
            SuggestionKind::Gloss { term, .. } => Some(term.to_lowercase()),
            _ => None,
        })
        .collect();
    let mut entries: Vec<(String, String)> = stylepack::glossary_list(doc)
        .into_iter()
        .filter(|(t, _)| !ours.contains(&t.to_lowercase()))
        .collect();
    for s in &st.suggestions {
        if let SuggestionKind::Gloss {
            term,
            definition,
            placement: Placement::Glossary,
            ..
        } = &s.kind
        {
            if s.status == Status::Accepted {
                entries.push((term.clone(), definition.clone()));
            }
        }
    }
    if entries.is_empty() {
        stylepack::remove_glossary_command(doc)
    } else {
        stylepack::glossary_command(doc, &entries)
    }
}

fn is_glossary_gloss(s: &Suggestion) -> bool {
    matches!(
        s.kind,
        SuggestionKind::Gloss {
            placement: Placement::Glossary,
            ..
        }
    )
}

fn push(scratch: &mut Document, cmds: &mut Vec<Command>, c: Command) {
    if c.clone().apply(scratch).is_ok() {
        cmds.push(c);
    }
}

/// Accept or reject suggestions `ids` as one command (one undo step).
/// `choice` is the form to keep for a consistency fix.
pub fn decide(doc: &Document, ids: &[u32], accept: bool, choice: Option<&str>) -> Command {
    let mut scratch = doc.clone();
    let mut st = state(doc);
    let mut cmds = Vec::new();
    let mut glossary = false;
    for id in ids {
        let Some(s) = st.get_mut(*id) else { continue };
        let target = if accept {
            Status::Accepted
        } else {
            Status::Rejected
        };
        if s.status == target && (!accept || in_effect(&scratch, s)) {
            continue;
        }
        let was_on = s.status == Status::Accepted;
        if accept || was_on {
            if let Some(c) = effect(&scratch, s, accept, choice) {
                push(&mut scratch, &mut cmds, c);
            } else if accept && !is_glossary_gloss(s) && !in_effect(&scratch, s) {
                // The text is gone or styled otherwise: nothing to accept.
                s.status = Status::Rejected;
                continue;
            }
        }
        glossary |= is_glossary_gloss(s);
        s.status = target;
    }
    if glossary {
        let c = glossary_for(&scratch, &st);
        push(&mut scratch, &mut cmds, c);
    }
    cmds.push(Command::SetManuscript(Some(Box::new(st))));
    Command::Batch(cmds)
}

/// Change where a gloss goes (footnote, endnote or glossary); an accepted
/// gloss moves there in the same step.
pub fn set_placement(doc: &Document, id: u32, placement: Placement) -> Command {
    let mut scratch = doc.clone();
    let mut cmds = Vec::new();
    let on = state(doc)
        .get(id)
        .is_some_and(|s| s.status == Status::Accepted);
    if on {
        let c = decide(&scratch, &[id], false, None);
        push(&mut scratch, &mut cmds, c);
    }
    let mut st = state(&scratch);
    if let Some(Suggestion {
        kind: SuggestionKind::Gloss { placement: p, .. },
        ..
    }) = st.get_mut(id)
    {
        *p = placement;
    }
    push(
        &mut scratch,
        &mut cmds,
        Command::SetManuscript(Some(Box::new(st))),
    );
    if on {
        let c = decide(&scratch, &[id], true, None);
        push(&mut scratch, &mut cmds, c);
    }
    Command::Batch(cmds)
}

/// Record new suggestions (known ones are skipped); those arriving accepted
/// take effect now. One command.
pub fn add(doc: &Document, items: Vec<NewSuggestion>) -> Command {
    let mut scratch = doc.clone();
    let mut st = state(doc);
    let mut cmds = Vec::new();
    let mut glossary = false;
    for (block, kind, status, source) in items {
        let n = st.suggestions.len();
        let id = st.add(block, kind, status, source);
        if st.suggestions.len() == n || status != Status::Accepted {
            continue;
        }
        let s = st.get_mut(id).expect("just added");
        if in_effect(&scratch, s) {
            continue;
        }
        match effect(&scratch, s, true, None) {
            Some(c) => push(&mut scratch, &mut cmds, c),
            None if is_glossary_gloss(s) => glossary = true,
            None => s.status = Status::Rejected,
        }
    }
    if glossary {
        let c = glossary_for(&scratch, &st);
        push(&mut scratch, &mut cmds, c);
    }
    cmds.push(Command::SetManuscript(Some(Box::new(st))));
    Command::Batch(cmds)
}

/// Put back accepted styling suggestions whose effect went missing (after a
/// new house style or edits), as one command. Notes and changed words are
/// left as they are.
pub fn reapply(doc: &Document) -> Command {
    let mut scratch = doc.clone();
    let mut st = state(doc);
    let mut cmds = Vec::new();
    for s in &mut st.suggestions {
        let styling = matches!(
            s.kind,
            SuggestionKind::Inline { .. }
                | SuggestionKind::Block { .. }
                | SuggestionKind::Marker { .. }
        );
        if styling && s.status == Status::Accepted && !in_effect(&scratch, s) {
            if let Some(c) = effect(&scratch, s, true, None) {
                push(&mut scratch, &mut cmds, c);
            }
        }
    }
    if doc.manuscript.is_some() {
        cmds.push(Command::SetManuscript(Some(Box::new(st))));
    }
    Command::Batch(cmds)
}

/// Blocks the rules must leave alone: styling the user turned off.
pub fn turned_off(doc: &Document) -> Vec<BlockId> {
    state(doc)
        .suggestions
        .iter()
        .filter(|s| {
            s.status == Status::Rejected
                && matches!(
                    s.kind,
                    SuggestionKind::Block { .. } | SuggestionKind::Marker { .. }
                )
        })
        .map(|s| s.block)
        .collect()
}

/// The rules' block styles and hidden notes as accepted suggestions.
pub fn from_findings(f: &Findings) -> Vec<NewSuggestion> {
    let mut v: Vec<NewSuggestion> = f
        .styled
        .iter()
        .map(|(b, st)| {
            (
                *b,
                SuggestionKind::Block { style: st.clone() },
                Status::Accepted,
                Source::Rules,
            )
        })
        .collect();
    for (b, text) in f.hidden.iter().zip(&f.editorial) {
        v.push((
            *b,
            SuggestionKind::Marker { text: text.clone() },
            Status::Accepted,
            Source::Rules,
        ));
    }
    v
}

/// Consistency findings as suggestions waiting for review.
pub fn from_variants(doc: &Document, vs: &[Variant], source: Source) -> Vec<NewSuggestion> {
    vs.iter()
        .filter_map(|v| {
            let keep = &v.forms.first()?.0;
            let first = consistency::occurrences(doc, v, keep, 1)
                .first()
                .map(|x| x.0)
                .or_else(|| doc.stories.first()?.blocks.first().map(|b| b.id))?;
            Some((
                first,
                SuggestionKind::Variant {
                    what: v.kind.label().to_string(),
                    forms: v.forms.clone(),
                    keep: None,
                },
                Status::Pending,
                source,
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pm_model::doc::{Role, Run, StyleSheet};
    use pm_model::page::{find_preset, PageSetup};
    use pm_model::units::Pt;

    fn doc() -> Document {
        let mut d = Document::new(
            PageSetup::for_preset(&find_preset("A5").unwrap()),
            StyleSheet::book(Pt(10.0)),
        );
        let s = d.add_story();
        d.push_block(s, Role::Heading(1), vec![Run::plain("Chapter One")]);
        d.push_block(
            s,
            Role::Paragraph,
            vec![Run::plain(
                "She read Moby-Dick by the kist. An e-mail came, then an email, then an email.",
            )],
        );
        d.push_block(
            s,
            Role::Paragraph,
            vec![Run::plain("\u{201c}Hello,\u{201d} he said.")],
        );
        d
    }

    fn id(d: &Document, i: usize) -> BlockId {
        d.stories[0].blocks[i].id
    }

    fn texts(d: &Document) -> Vec<String> {
        d.stories[0].blocks.iter().map(|b| b.text()).collect()
    }

    #[test]
    fn styling_takes_effect_and_toggles_off_and_on() {
        let mut d = doc();
        let b = id(&d, 1);
        let words = texts(&d);
        add(
            &d,
            vec![
                (
                    b,
                    SuggestionKind::Inline {
                        style: "Title".into(),
                        start: 9,
                        text: "Moby-Dick".into(),
                    },
                    Status::Accepted,
                    Source::Ai,
                ),
                (
                    id(&d, 2),
                    SuggestionKind::Block {
                        style: "Dialogue".into(),
                    },
                    Status::Accepted,
                    Source::Rules,
                ),
            ],
        )
        .apply(&mut d)
        .unwrap();
        let st = state(&d);
        assert_eq!(st.suggestions.len(), 2);
        assert!(st.suggestions.iter().all(|s| in_effect(&d, s)));
        assert_eq!(d.stories[0].blocks[2].style.as_deref(), Some("Dialogue"));
        // Off, as one step, then undo.
        let ids: Vec<u32> = st.suggestions.iter().map(|s| s.id).collect();
        let inv = decide(&d, &ids, false, None).apply(&mut d).unwrap();
        assert!(d.stories[0].blocks[1]
            .runs
            .iter()
            .all(|r| r.char_style.is_none()));
        assert_eq!(d.stories[0].blocks[2].style, None);
        assert_eq!(turned_off(&d), vec![id(&d, 2)]);
        assert!(state(&d)
            .suggestions
            .iter()
            .all(|s| s.status == Status::Rejected));
        inv.apply(&mut d).unwrap();
        assert!(state(&d).suggestions.iter().all(|s| in_effect(&d, s)));
        assert_eq!(texts(&d), words, "styling never changes words");
        // Lost styling comes back with reapply.
        let mut x = d.stories[0].blocks[1].clone();
        x.runs = vec![Run::plain(x.text())];
        x.style = None;
        Command::ReplaceBlock { block: Box::new(x) }
            .apply(&mut d)
            .unwrap();
        assert!(!in_effect(&d, &state(&d).suggestions[0]));
        reapply(&d).apply(&mut d).unwrap();
        assert!(in_effect(&d, &state(&d).suggestions[0]));
    }

    #[test]
    fn glosses_go_to_footnotes_endnotes_or_the_glossary() {
        let mut d = doc();
        let b = id(&d, 1);
        let gloss = |placement| SuggestionKind::Gloss {
            term: "kist".into(),
            at: 30,
            definition: "A wooden chest (Scots).".into(),
            placement,
            note: None,
        };
        add(
            &d,
            vec![(b, gloss(Placement::Footnote), Status::Pending, Source::Ai)],
        )
        .apply(&mut d)
        .unwrap();
        assert!(d.notes.is_empty(), "never inserted without acceptance");
        let gid = state(&d).suggestions[0].id;
        decide(&d, &[gid], true, None).apply(&mut d).unwrap();
        assert_eq!(d.notes.len(), 1);
        assert_eq!(d.notes[0].kind, NoteKind::Footnote);
        // Move it to the endnotes, then to the glossary.
        set_placement(&d, gid, Placement::Endnote)
            .apply(&mut d)
            .unwrap();
        assert_eq!(d.notes.len(), 1);
        assert_eq!(d.notes[0].kind, NoteKind::Endnote);
        let words = texts(&d);
        set_placement(&d, gid, Placement::Glossary)
            .apply(&mut d)
            .unwrap();
        assert!(d.notes.is_empty());
        assert_eq!(
            stylepack::glossary_list(&d),
            vec![("kist".to_string(), "A wooden chest (Scots).".to_string())]
        );
        assert!(in_effect(&d, &state(&d).suggestions[0]));
        assert_eq!(&texts(&d)[..3], &words[..3], "body words unchanged");
        // Turning it off removes the glossary again.
        decide(&d, &[gid], false, None).apply(&mut d).unwrap();
        assert!(stylepack::glossary_list(&d).is_empty());
        assert_eq!(texts(&d), words);
    }

    #[test]
    fn variants_wait_and_change_words_only_when_accepted() {
        let mut d = doc();
        let vs = consistency::check(&d);
        assert_eq!(vs.len(), 1);
        add(&d, from_variants(&d, &vs, Source::Rules))
            .apply(&mut d)
            .unwrap();
        let s = state(&d).suggestions[0].clone();
        assert_eq!(s.status, Status::Pending);
        assert_eq!(ranges(&d, &s).len(), 1, "one e-mail to change");
        assert!(texts(&d)[1].contains("e-mail"));
        decide(&d, &[s.id], true, Some("email"))
            .apply(&mut d)
            .unwrap();
        assert!(!texts(&d)[1].contains("e-mail"));
        let s = state(&d).suggestions[0].clone();
        assert_eq!(s.status, Status::Accepted);
        assert!(ranges(&d, &s).is_empty());
        // Known suggestions are not added twice.
        let again = from_variants(&doc(), &consistency::check(&doc()), Source::Rules);
        add(&d, again).apply(&mut d).unwrap();
        assert_eq!(state(&d).suggestions.len(), 1);
    }

    #[test]
    fn rule_findings_become_accepted_suggestions() {
        let mut d = doc();
        let (cmd, f) = crate::manuscript::detect(&d);
        cmd.apply(&mut d).unwrap();
        add(&d, from_findings(&f)).apply(&mut d).unwrap();
        let st = state(&d);
        assert_eq!(st.groups(), vec![("Dialogue".to_string(), 1, 1)]);
    }
}
