//! IMP-21: compact page descriptions, batched to a token budget.

use std::collections::HashMap;

use pm_model::doc::{BlockId, Document, Role};
use pm_model::import::ImportReport;
use serde::Serialize;

/// Characters kept from the start / end of a long block.
pub const PREVIEW_HEAD: usize = 160;
pub const PREVIEW_TAIL: usize = 40;
/// Default input budget per batch, in estimated tokens.
pub const DEFAULT_BATCH_TOKENS: usize = 6000;
/// Blocks per pseudo-page when the source has no page numbers.
const BLOCKS_PER_PSEUDO_PAGE: usize = 40;

/// What the model sees about one block.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BlockDesc {
    pub id: u64,
    /// Source page (1-based), if known.
    pub page: Option<u32>,
    /// Current role as the model's role name ("heading", "paragraph", …).
    pub role: &'static str,
    /// Heading or list level.
    pub level: Option<u8>,
    pub ordered: Option<bool>,
    pub preview: String,
    pub chars: usize,
    /// Font features from the source (`prov.source_style`).
    pub font: Option<String>,
    pub bbox: Option<[f32; 4]>,
    pub confidence: Option<f32>,
    /// Why the importer flagged it.
    pub flag: Option<String>,
}

/// A group of consecutive blocks (whole pages where possible) sent in one call.
#[derive(Debug, Clone, PartialEq)]
pub struct PageBatch {
    pub index: usize,
    pub blocks: Vec<BlockDesc>,
    /// First block after the batch, shown as context for `merge_with_next`.
    pub next: Option<BlockDesc>,
    /// Rendered description (the user message body).
    pub text: String,
    pub est_tokens: usize,
}

impl PageBatch {
    pub fn ids(&self) -> impl Iterator<Item = BlockId> + '_ {
        self.blocks.iter().map(|b| BlockId(b.id))
    }

    pub fn pages(&self) -> (Option<u32>, Option<u32>) {
        (
            self.blocks.iter().filter_map(|b| b.page).min(),
            self.blocks.iter().filter_map(|b| b.page).max(),
        )
    }

    pub fn preview_chars(&self) -> usize {
        self.blocks.iter().map(|b| b.preview.chars().count()).sum()
    }
}

/// Model-facing role name and level.
pub fn role_name(role: Role) -> (&'static str, Option<u8>, Option<bool>) {
    match role {
        Role::Heading(l) => ("heading", Some(l), None),
        Role::Paragraph => ("paragraph", None, None),
        Role::ListItem { level, ordered } => ("list_item", Some(level), Some(ordered)),
        Role::BlockQuote => ("quote", None, None),
        Role::Caption => ("caption", None, None),
        Role::Code => ("code", None, None),
        Role::Table => ("table", None, None),
        Role::Figure => ("figure", None, None),
        Role::PageBreak => ("page_break", None, None),
        Role::SceneBreak => ("scene_break", None, None),
    }
}

/// First [`PREVIEW_HEAD`] + last [`PREVIEW_TAIL`] characters, whitespace collapsed.
pub fn preview(text: &str) -> String {
    let t: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let n = t.chars().count();
    if n <= PREVIEW_HEAD + PREVIEW_TAIL + 10 {
        return t;
    }
    let head: String = t.chars().take(PREVIEW_HEAD).collect();
    let tail: String = t.chars().skip(n - PREVIEW_TAIL).collect();
    format!("{head} … {tail}")
}

fn describe_block(b: &pm_model::doc::Block, flags: &HashMap<BlockId, String>) -> BlockDesc {
    let (role, level, ordered) = role_name(b.role);
    let text = match (&b.figure, b.role) {
        (Some(f), Role::Figure) if b.runs.is_empty() => format!("[image] {}", f.alt),
        _ => b.text(),
    };
    let prov = b.prov.clone().unwrap_or_default();
    BlockDesc {
        id: b.id.0,
        page: prov.page,
        role,
        level,
        ordered,
        preview: preview(&text),
        chars: text.chars().count(),
        font: prov.source_style,
        bbox: prov.bbox,
        confidence: prov.confidence,
        flag: flags.get(&b.id).cloned(),
    }
}

/// One line of the description.
pub fn render_line(d: &BlockDesc) -> String {
    let mut s = format!("[{}]", d.id);
    if let Some(p) = d.page {
        s += &format!(" p{p}");
    }
    if let Some([x, y, w, h]) = d.bbox {
        s += &format!(" box={x:.0},{y:.0},{w:.0},{h:.0}");
    }
    s += &format!(" role={}", d.role);
    if let Some(l) = d.level {
        s += &format!("/{l}");
    }
    if d.ordered == Some(true) {
        s += " ordered";
    }
    if let Some(c) = d.confidence {
        s += &format!(" conf={c:.2}");
    }
    if let Some(f) = &d.font {
        s += &format!(" font={}", json_str(f));
    }
    s += &format!(" chars={}", d.chars);
    if let Some(f) = &d.flag {
        s += &format!(" FLAG={}", json_str(f));
    }
    s += &format!(" text={}", json_str(&d.preview));
    s
}

fn json_str(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_default()
}

fn estimate_tokens(s: &str) -> usize {
    s.len().div_ceil(3)
}

fn render_batch(index: usize, blocks: &[BlockDesc], next: Option<&BlockDesc>) -> String {
    let mut out = format!(
        "Batch {} — {} blocks in reading order:\n",
        index + 1,
        blocks.len()
    );
    for b in blocks {
        out += &render_line(b);
        out.push('\n');
    }
    if let Some(n) = next {
        out += "\nContext only (next block after this batch; do not label it):\n";
        out += &render_line(n);
        out.push('\n');
    }
    out
}

/// Describe every top-level story block, grouped by source page and batched so
/// each batch stays under `budget_tokens` (whole pages where possible).
pub fn describe_with_budget(
    doc: &Document,
    report: &ImportReport,
    budget_tokens: usize,
) -> Vec<PageBatch> {
    let flags: HashMap<BlockId, String> = report
        .flags
        .iter()
        .map(|f| (f.block, f.reason.clone()))
        .collect();
    let all: Vec<BlockDesc> = doc
        .stories
        .iter()
        .flat_map(|s| s.blocks.iter())
        .map(|b| describe_block(b, &flags))
        .collect();

    // Page groups: consecutive blocks on the same page (or pseudo-pages).
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut last_key: Option<Option<u32>> = None;
    for (i, d) in all.iter().enumerate() {
        let new_group = match (last_key, d.page) {
            (Some(Some(prev)), Some(p)) => prev != p,
            (Some(None), None) => groups
                .last()
                .is_some_and(|g| g.len() >= BLOCKS_PER_PSEUDO_PAGE),
            (None, _) => true,
            _ => true,
        };
        if new_group {
            groups.push(Vec::new());
        }
        groups.last_mut().unwrap().push(i);
        last_key = Some(d.page);
    }

    let budget = budget_tokens.max(500);
    let line_tokens: Vec<usize> = all
        .iter()
        .map(|d| estimate_tokens(&render_line(d)) + 1)
        .collect();
    let mut batches_idx: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    let mut cur_tokens = 0;
    for g in groups {
        let g_tokens: usize = g.iter().map(|&i| line_tokens[i]).sum();
        if !cur.is_empty() && cur_tokens + g_tokens > budget {
            batches_idx.push(std::mem::take(&mut cur));
            cur_tokens = 0;
        }
        if g_tokens > budget {
            // A page larger than the budget is split by blocks.
            for i in g {
                if !cur.is_empty() && cur_tokens + line_tokens[i] > budget {
                    batches_idx.push(std::mem::take(&mut cur));
                    cur_tokens = 0;
                }
                cur.push(i);
                cur_tokens += line_tokens[i];
            }
        } else {
            cur.extend(g);
            cur_tokens += g_tokens;
        }
    }
    if !cur.is_empty() {
        batches_idx.push(cur);
    }

    batches_idx
        .into_iter()
        .enumerate()
        .map(|(index, idx)| {
            let blocks: Vec<BlockDesc> = idx.iter().map(|&i| all[i].clone()).collect();
            let next = idx.last().and_then(|&i| all.get(i + 1)).cloned();
            let text = render_batch(index, &blocks, next.as_ref());
            let est_tokens = estimate_tokens(&text);
            PageBatch {
                index,
                blocks,
                next,
                text,
                est_tokens,
            }
        })
        .collect()
}

/// [`describe_with_budget`] with [`DEFAULT_BATCH_TOKENS`].
pub fn describe(doc: &Document, report: &ImportReport) -> Vec<PageBatch> {
    describe_with_budget(doc, report, DEFAULT_BATCH_TOKENS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_keeps_head_and_tail() {
        let long = "word ".repeat(200) + "THE END";
        let p = preview(&long);
        assert!(p.starts_with("word word"));
        assert!(p.ends_with("THE END"));
        assert!(p.contains(" … "));
        assert!(p.chars().count() <= PREVIEW_HEAD + PREVIEW_TAIL + 3);
        assert_eq!(preview("  short\n text "), "short text");
    }
}
