//! Turn validated labels into one undoable `Command::Batch`.

use std::collections::{HashMap, HashSet};

use pm_model::doc::{Block, BlockId, Document, Provenance, Role, Run};
use pm_model::edit::Command;
use serde::Serialize;

use super::describe::preview;
use super::validate::BatchLabels;

/// Confidence below which a label is listed for the review panel (IMP-25).
pub const LOW_CONFIDENCE: f32 = 0.6;

/// What the semantic pass changed, for the import review panel.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct ChangeSummary {
    pub roles_changed: usize,
    pub pages_reordered: usize,
    pub blocks_moved: usize,
    pub merged: usize,
    pub captions_linked: usize,
    /// Removed running heads / page numbers: (id, text preview).
    pub furniture_dropped: Vec<(BlockId, String)>,
    /// Labels with confidence below [`LOW_CONFIDENCE`], in document order.
    pub low_confidence: Vec<BlockId>,
    /// Batches where the AI result failed validation and the importer's roles were kept.
    pub fallback_batches: Vec<usize>,
    /// Batches re-run on the strong model.
    pub escalated_batches: Vec<usize>,
    pub cache_hits: usize,
    pub api_calls: usize,
    pub usd: f64,
    /// Human-readable change list.
    pub changes: Vec<String>,
    /// Notes such as "rules-only mode".
    pub notes: Vec<String>,
}

impl ChangeSummary {
    /// One line for the status bar.
    pub fn headline(&self) -> String {
        let mut parts = vec![format!("{} roles changed", self.roles_changed)];
        if self.pages_reordered > 0 {
            parts.push(format!("{} pages reordered", self.pages_reordered));
        }
        if self.merged > 0 {
            parts.push(format!("{} split paragraphs joined", self.merged));
        }
        if self.captions_linked > 0 {
            parts.push(format!("{} captions linked", self.captions_linked));
        }
        if !self.furniture_dropped.is_empty() {
            parts.push(format!(
                "{} running heads/page numbers removed",
                self.furniture_dropped.len()
            ));
        }
        if !self.low_confidence.is_empty() {
            parts.push(format!("{} to review", self.low_confidence.len()));
        }
        parts.join(" · ")
    }
}

struct Builder {
    scratch: Document,
    cmds: Vec<Command>,
}

impl Builder {
    fn push(&mut self, cmd: Command) -> bool {
        match cmd.clone().apply(&mut self.scratch) {
            Ok(_) => {
                self.cmds.push(cmd);
                true
            }
            Err(_) => false,
        }
    }

    fn locate(&self, id: BlockId) -> Option<(usize, usize)> {
        self.scratch
            .stories
            .iter()
            .enumerate()
            .find_map(|(si, s)| s.blocks.iter().position(|b| b.id == id).map(|bi| (si, bi)))
    }
}

fn is_text(r: Role) -> bool {
    matches!(
        r,
        Role::Paragraph | Role::ListItem { .. } | Role::BlockQuote | Role::Code | Role::Caption
    )
}

/// Join the runs of a paragraph split across a page/column. Text is kept
/// verbatim; only a joining space is added where neither side has one (none
/// after a hyphen followed by a lower-case letter, i.e. a hyphenated word).
pub fn join_runs(a: &[Run], b: &[Run]) -> Vec<Run> {
    let at: String = a.iter().map(|r| r.text.as_str()).collect();
    let bt: String = b.iter().map(|r| r.text.as_str()).collect();
    let a_ends_space = at.chars().last().is_none_or(char::is_whitespace);
    let b_starts_space = bt.chars().next().is_none_or(char::is_whitespace);
    let mut rev = at.chars().rev();
    let hyphenated = rev.next() == Some('-')
        && rev.next().is_some_and(char::is_alphabetic)
        && bt.chars().next().is_some_and(char::is_lowercase);
    let mut out = a.to_vec();
    if !(a_ends_space || b_starts_space || hyphenated) {
        match out.last_mut() {
            Some(r) if r.note.is_none() => r.text.push(' '),
            _ => out.push(Run::plain(" ")),
        }
    }
    out.extend(b.iter().cloned());
    out
}

fn short(b: &Block) -> String {
    let p = preview(&b.text());
    if p.chars().count() > 50 {
        format!("{}…", p.chars().take(50).collect::<String>())
    } else {
        p
    }
}

/// Build the command for a set of validated batch results. Every sub-command is
/// applied to a scratch copy as it is generated, so the batch applies cleanly to
/// `doc` and its inverse restores `doc` exactly.
pub fn build_command(doc: &Document, results: &[BatchLabels]) -> (Command, ChangeSummary) {
    let mut s = ChangeSummary::default();
    let mut bld = Builder {
        scratch: doc.clone(),
        cmds: Vec::new(),
    };

    // 1. Running heads, footers and page numbers.
    let mut dropped = HashSet::new();
    for r in results {
        for &id in &r.furniture {
            let Some(b) = bld.scratch.block(id).cloned() else {
                continue;
            };
            if bld.push(Command::Delete { block: id }) {
                dropped.insert(id);
                s.changes.push(format!(
                    "Removed running head/page number \"{}\"",
                    short(&b)
                ));
                s.furniture_dropped.push((id, preview(&b.text())));
            }
        }
    }

    // 2. Roles.
    for r in results {
        for l in &r.labels {
            if l.confidence < LOW_CONFIDENCE && !dropped.contains(&l.id) {
                s.low_confidence.push(l.id);
            }
            let Some(b) = bld.scratch.block(l.id).cloned() else {
                continue;
            };
            if b.role == l.role {
                continue;
            }
            let mut nb = b.clone();
            nb.role = l.role;
            let mut prov = nb.prov.take().unwrap_or_else(Provenance::default);
            prov.labelled_by = Some(format!("ai:{}", r.model));
            prov.confidence = Some(l.confidence);
            nb.prov = Some(prov);
            if bld.push(Command::ReplaceBlock {
                block: Box::new(nb),
            }) {
                s.roles_changed += 1;
                s.changes.push(format!(
                    "{} → {}: \"{}\"",
                    b.role.label(),
                    l.role.label(),
                    short(&b)
                ));
            }
        }
    }

    // 3. Reading order: place the page's blocks contiguously, in the given order,
    //    starting where the page's first block currently is.
    for r in results {
        for order in &r.reading_orders {
            let order: Vec<BlockId> = order
                .iter()
                .copied()
                .filter(|id| !dropped.contains(id))
                .collect();
            let locs: Vec<(usize, usize)> = order.iter().filter_map(|&id| bld.locate(id)).collect();
            if locs.len() != order.len() || locs.is_empty() {
                continue;
            }
            let story = locs[0].0;
            if locs.iter().any(|l| l.0 != story) {
                continue;
            }
            let start = locs.iter().map(|l| l.1).min().unwrap();
            let mut moved = 0;
            for (j, &id) in order.iter().enumerate() {
                let Some((_, cur)) = bld.locate(id) else {
                    continue;
                };
                if cur != start + j
                    && bld.push(Command::Move {
                        block: id,
                        to: start + j,
                    })
                {
                    moved += 1;
                }
            }
            if moved > 0 {
                s.pages_reordered += 1;
                s.blocks_moved += moved;
                s.changes
                    .push(format!("Fixed reading order of {} blocks", order.len()));
            }
        }
    }

    // 4. Captions: absorb into an uncaptioned figure, else keep beside the target.
    for r in results {
        for &(cap, target) in &r.captions {
            let (Some(c), Some(t)) = (
                bld.scratch.block(cap).cloned(),
                bld.scratch.block(target).cloned(),
            ) else {
                continue;
            };
            if t.role == Role::Figure && t.text().trim().is_empty() {
                let mut nt = t.clone();
                nt.runs = c.runs.clone();
                let ok = bld.push(Command::ReplaceBlock {
                    block: Box::new(nt),
                });
                if ok && bld.push(Command::Delete { block: cap }) {
                    s.captions_linked += 1;
                    s.changes
                        .push(format!("Attached caption \"{}\" to its figure", short(&c)));
                }
                continue;
            }
            let (Some((cs, ci)), Some((ts, ti))) = (bld.locate(cap), bld.locate(target)) else {
                continue;
            };
            if cs != ts {
                continue;
            }
            let to = if ci < ti { ti } else { ti + 1 };
            if ci != ti + 1 && !bld.push(Command::Move { block: cap, to }) {
                continue;
            }
            s.captions_linked += 1;
            s.changes.push(format!(
                "Linked caption \"{}\" to its {}",
                short(&c),
                t.role.label().to_lowercase()
            ));
        }
    }

    // 5. Paragraphs split across pages/columns, in document order.
    let mut merge_ids: Vec<BlockId> = results
        .iter()
        .flat_map(|r| r.merges.iter().copied())
        .collect();
    let order_of: HashMap<BlockId, (usize, usize)> = merge_ids
        .iter()
        .filter_map(|&id| bld.locate(id).map(|l| (id, l)))
        .collect();
    merge_ids.retain(|id| order_of.contains_key(id));
    merge_ids.sort_by_key(|id| order_of[id]);
    let mut alias: HashMap<BlockId, BlockId> = HashMap::new();
    for id in merge_ids {
        let mut surv = id;
        while let Some(&a) = alias.get(&surv) {
            surv = a;
        }
        let Some((si, bi)) = bld.locate(surv) else {
            continue;
        };
        let blocks = &bld.scratch.stories[si].blocks;
        let (a, Some(b)) = (blocks[bi].clone(), blocks.get(bi + 1).cloned()) else {
            continue;
        };
        if !is_text(a.role) || !is_text(b.role) || a.table.is_some() || b.table.is_some() {
            continue;
        }
        let mut na = a.clone();
        na.runs = join_runs(&a.runs, &b.runs);
        let ok = bld.push(Command::ReplaceBlock {
            block: Box::new(na),
        });
        if ok && bld.push(Command::Delete { block: b.id }) {
            alias.insert(b.id, surv);
            s.merged += 1;
            s.changes.push(format!(
                "Joined \"{}\" with the paragraph continuing on the next page",
                short(&a)
            ));
        }
    }

    // Low-confidence ids that were merged away point at their survivor.
    let mut seen = HashSet::new();
    s.low_confidence = s
        .low_confidence
        .iter()
        .map(|id| {
            let mut x = *id;
            while let Some(&a) = alias.get(&x) {
                x = a;
            }
            x
        })
        .filter(|id| seen.insert(*id))
        .collect();

    (Command::Batch(bld.cmds), s)
}
