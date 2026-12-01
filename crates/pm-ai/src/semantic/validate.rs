//! IMP-22 output schema and IMP-23 validator.
//!
//! The model only labels, reorders and links block IDs. It never returns text:
//! the schema has no text field and unknown fields are rejected, so content can
//! never be altered or invented by the semantic pass.

use std::collections::{HashMap, HashSet};

use pm_model::doc::{BlockId, Role};
use serde::Deserialize;
use serde_json::{json, Value};

use super::describe::PageBatch;

/// Role names the model may use.
pub const ROLE_NAMES: [&str; 10] = [
    "heading",
    "paragraph",
    "list_item",
    "quote",
    "caption",
    "code",
    "table",
    "figure",
    "page_break",
    "scene_break",
];

/// JSON schema for structured output (all fields required, no extras).
pub fn output_schema() -> Value {
    let nullable = |t: &str| json!({"anyOf": [{"type": t}, {"type": "null"}]});
    json!({
        "type": "object",
        "properties": {
            "blocks": {
                "type": "array",
                "description": "One entry per block ID in the batch, each exactly once.",
                "items": {
                    "type": "object",
                    "properties": {
                        "id": {"type": "integer"},
                        "role": {"type": "string", "enum": ROLE_NAMES},
                        "level": nullable("integer"),
                        "ordered": nullable("boolean"),
                        "caption_for": nullable("integer"),
                        "confidence": {"type": "number"}
                    },
                    "required": ["id", "role", "level", "ordered", "caption_for", "confidence"],
                    "additionalProperties": false
                }
            },
            "reading_order": {
                "type": "array",
                "description": "Only for pages whose order is wrong: all block IDs of that page in the correct order.",
                "items": {
                    "type": "object",
                    "properties": {
                        "page": nullable("integer"),
                        "ids": {"type": "array", "items": {"type": "integer"}}
                    },
                    "required": ["page", "ids"],
                    "additionalProperties": false
                }
            },
            "merge_with_next": {"type": "array", "items": {"type": "integer"}},
            "drop_as_furniture": {"type": "array", "items": {"type": "integer"}}
        },
        "required": ["blocks", "reading_order", "merge_with_next", "drop_as_furniture"],
        "additionalProperties": false
    })
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLabel {
    id: i64,
    role: String,
    #[serde(default)]
    level: Option<i64>,
    #[serde(default)]
    ordered: Option<bool>,
    #[serde(default)]
    caption_for: Option<i64>,
    confidence: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawOrder {
    #[serde(default)]
    page: Option<i64>,
    ids: Vec<i64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawResult {
    blocks: Vec<RawLabel>,
    #[serde(default)]
    reading_order: Vec<RawOrder>,
    #[serde(default)]
    merge_with_next: Vec<i64>,
    #[serde(default)]
    drop_as_furniture: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    pub id: BlockId,
    pub role: Role,
    pub confidence: f32,
}

/// A validated batch result.
#[derive(Debug, Clone, PartialEq)]
pub struct BatchLabels {
    /// Model that produced it (`ai:<model>` provenance).
    pub model: String,
    pub labels: Vec<Label>,
    /// (caption block, figure/table block).
    pub captions: Vec<(BlockId, BlockId)>,
    /// Full corrected order for a page.
    pub reading_orders: Vec<Vec<BlockId>>,
    pub merges: Vec<BlockId>,
    pub furniture: Vec<BlockId>,
}

impl BatchLabels {
    pub fn average_confidence(&self) -> f32 {
        if self.labels.is_empty() {
            return 1.0;
        }
        self.labels.iter().map(|l| l.confidence).sum::<f32>() / self.labels.len() as f32
    }
}

/// Pull the JSON object out of the model's text (tolerates code fences).
fn extract_json(text: &str) -> &str {
    let t = text.trim();
    match (t.find('{'), t.rfind('}')) {
        (Some(a), Some(b)) if b > a => &t[a..=b],
        _ => t,
    }
}

fn role_from(name: &str, level: Option<i64>, ordered: Option<bool>) -> Result<Role, String> {
    Ok(match name {
        "heading" => {
            let l = level.ok_or("heading needs a level 1–6")?;
            if !(1..=6).contains(&l) {
                return Err(format!("heading level {l} is outside 1–6"));
            }
            Role::Heading(l as u8)
        }
        "paragraph" => Role::Paragraph,
        "list_item" => {
            let l = level.unwrap_or(1);
            if !(1..=9).contains(&l) {
                return Err(format!("list level {l} is outside 1–9"));
            }
            Role::ListItem {
                level: l as u8,
                ordered: ordered.unwrap_or(false),
            }
        }
        "quote" => Role::BlockQuote,
        "caption" => Role::Caption,
        "code" => Role::Code,
        "table" => Role::Table,
        "figure" => Role::Figure,
        "page_break" => Role::PageBreak,
        "scene_break" => Role::SceneBreak,
        other => return Err(format!("unknown role \"{other}\"")),
    })
}

/// Roles whose content lives outside `runs`; a block can neither gain nor lose them.
fn is_structural(r: Role) -> bool {
    matches!(r, Role::Table | Role::Figure | Role::PageBreak)
}

/// Validate the model's text against the batch. `current` gives each block's
/// current role. Returns every problem found, for the retry prompt.
pub fn validate(
    text: &str,
    batch: &PageBatch,
    current: &HashMap<BlockId, Role>,
    model: &str,
) -> Result<BatchLabels, Vec<String>> {
    let raw: RawResult = serde_json::from_str(extract_json(text))
        .map_err(|e| vec![format!("output is not valid JSON for the schema: {e}")])?;
    let mut errors = Vec::new();
    let ids: Vec<BlockId> = batch.ids().collect();
    let in_batch: HashSet<BlockId> = ids.iter().copied().collect();
    let pos: HashMap<BlockId, usize> = ids.iter().enumerate().map(|(i, &b)| (b, i)).collect();
    let page_of: HashMap<BlockId, Option<u32>> = batch
        .blocks
        .iter()
        .map(|b| (BlockId(b.id), b.page))
        .collect();
    let known = |id: i64, what: &str, errors: &mut Vec<String>| -> Option<BlockId> {
        let b = BlockId(id.max(0) as u64);
        if id <= 0 || !in_batch.contains(&b) {
            errors.push(format!("{what}: unknown block id {id}"));
            None
        } else {
            Some(b)
        }
    };

    let mut labels = Vec::new();
    let mut captions = Vec::new();
    let mut seen = HashSet::new();
    for l in &raw.blocks {
        let Some(id) = known(l.id, "blocks", &mut errors) else {
            continue;
        };
        if !seen.insert(id) {
            errors.push(format!("blocks: id {} appears more than once", l.id));
            continue;
        }
        let role = match role_from(&l.role, l.level, l.ordered) {
            Ok(r) => r,
            Err(e) => {
                errors.push(format!("block {}: {e}", l.id));
                continue;
            }
        };
        let cur = current.get(&id).copied().unwrap_or(Role::Paragraph);
        if (is_structural(role) || is_structural(cur)) && role != cur {
            errors.push(format!(
                "block {}: cannot change role from {} to {} (content would be lost)",
                l.id,
                cur.label(),
                role.label()
            ));
            continue;
        }
        if let Some(target) = l.caption_for {
            let tb = BlockId(target.max(0) as u64);
            match current.get(&tb) {
                Some(Role::Figure | Role::Table) => captions.push((id, tb)),
                Some(_) => errors.push(format!(
                    "block {}: caption_for {target} is not a figure or table",
                    l.id
                )),
                None => errors.push(format!("block {}: caption_for unknown id {target}", l.id)),
            }
            if !matches!(role, Role::Caption) {
                errors.push(format!("block {}: caption_for requires role caption", l.id));
            }
        }
        labels.push(Label {
            id,
            role,
            confidence: if l.confidence.is_finite() {
                l.confidence.clamp(0.0, 1.0) as f32
            } else {
                0.0
            },
        });
    }
    let missing: Vec<String> = ids
        .iter()
        .filter(|b| !seen.contains(b))
        .map(|b| b.0.to_string())
        .collect();
    if !missing.is_empty() {
        errors.push(format!(
            "blocks: missing ids {} (every block must be labelled exactly once)",
            missing.join(", ")
        ));
    }

    let mut reading_orders = Vec::new();
    for o in &raw.reading_order {
        let mut order = Vec::new();
        let mut dup = HashSet::new();
        let mut ok = true;
        for &i in &o.ids {
            match known(i, "reading_order", &mut errors) {
                Some(b) if dup.insert(b) => order.push(b),
                Some(_) => {
                    errors.push(format!("reading_order: id {i} listed twice"));
                    ok = false;
                }
                None => ok = false,
            }
        }
        if !ok || order.is_empty() {
            continue;
        }
        let page = page_of[&order[0]];
        if order.iter().any(|b| page_of[b] != page) {
            errors.push("reading_order: an entry mixes blocks from different pages".into());
            continue;
        }
        let expected: HashSet<BlockId> =
            ids.iter().copied().filter(|b| page_of[b] == page).collect();
        let got: HashSet<BlockId> = order.iter().copied().collect();
        if got != expected {
            let dropped: Vec<String> = expected.difference(&got).map(|b| b.0.to_string()).collect();
            errors.push(format!(
                "reading_order for page {}: must list every block of the page; missing {}",
                o.page.map(|p| p.to_string()).unwrap_or_else(|| "?".into()),
                dropped.join(", ")
            ));
            continue;
        }
        let mut sorted = order.clone();
        sorted.sort_by_key(|b| pos[b]);
        if sorted != order {
            reading_orders.push(order);
        }
    }

    let mut furniture = Vec::new();
    for &i in &raw.drop_as_furniture {
        if let Some(b) = known(i, "drop_as_furniture", &mut errors) {
            if is_structural(current.get(&b).copied().unwrap_or(Role::Paragraph)) {
                errors.push(format!("drop_as_furniture: block {i} is a table/figure"));
            } else if !furniture.contains(&b) {
                furniture.push(b);
            }
        }
    }
    let mut merges = Vec::new();
    for &i in &raw.merge_with_next {
        if let Some(b) = known(i, "merge_with_next", &mut errors) {
            if furniture.contains(&b) {
                errors.push(format!(
                    "merge_with_next: block {i} is also dropped as furniture"
                ));
            } else if !merges.contains(&b) {
                merges.push(b);
            }
        }
    }

    if errors.is_empty() {
        Ok(BatchLabels {
            model: model.to_string(),
            labels,
            captions,
            reading_orders,
            merges,
            furniture,
        })
    } else {
        Err(errors)
    }
}
