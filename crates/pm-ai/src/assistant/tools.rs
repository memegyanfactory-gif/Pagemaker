//! AI-01 tool layer: JSON-schema tools mapping onto `pm_model::edit::Command`,
//! plus read-only tools. Edit tools are applied to a scratch copy (so later
//! reads see them) and collected into one proposed batch.

use pm_model::doc::{Align, BlockId, Document, Emphasis, Family, ParagraphStyle, Role, Run};
use pm_model::edit::Command;
use pm_model::page::{find_preset, Orientation, PageSize};
use pm_model::units::{parse_length, Pt, Unit};
use serde::Serialize;
use serde_json::{json, Value};

use crate::provider::ToolDef;
use crate::semantic::role_name;
use crate::templates;

/// Layout facts the app passes in (from `pm-layout`'s result).
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct LayoutFacts {
    pub pages: u32,
    /// Text did not fit in the available pages/frames.
    pub overset: bool,
    /// First block that did not fit, if any.
    pub overset_from: Option<BlockId>,
    pub widows: Vec<LineIssue>,
    pub orphans: Vec<LineIssue>,
    /// Headings left at the bottom of a frame.
    pub stranded_headings: Vec<LineIssue>,
    /// Page (1-based) on which each block starts.
    pub block_pages: Vec<(BlockId, u32)>,
    /// Any other observations ("3 lines overfull on page 4").
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LineIssue {
    pub page: u32,
    pub block: BlockId,
}

/// Names of the tools that only read.
pub const READ_TOOLS: [&str; 6] = [
    "get_outline",
    "get_blocks",
    "find_text",
    "get_page_setup",
    "get_styles",
    "get_layout_stats",
];

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> ToolDef {
    ToolDef {
        name: name.into(),
        description: description.into(),
        input_schema: json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false
        }),
    }
}

const EDITABLE_ROLES: [&str; 6] = [
    "heading",
    "paragraph",
    "list_item",
    "quote",
    "caption",
    "code",
];
const STYLE_TARGETS: [&str; 14] = [
    "body",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "list_item",
    "quote",
    "caption",
    "code",
    "footnote",
    "table_cell",
    "all_headings",
];

/// All tool definitions, in a fixed order (stable for prompt caching).
pub fn tool_defs() -> Vec<ToolDef> {
    let length = json!({"type": ["string", "number"], "description": "Length: a number in points or a string with units, e.g. \"18mm\", \"0.75in\", \"12pt\", \"3p6\"."});
    let runs = json!({
        "type": "array",
        "description": "Text runs. Keep formatting minimal; prefer styles.",
        "items": {
            "type": "object",
            "properties": {
                "text": {"type": "string"},
                "bold": {"type": "boolean"},
                "italic": {"type": "boolean"},
                "underline": {"type": "boolean"},
                "link": {"type": "string"}
            },
            "required": ["text"],
            "additionalProperties": false
        }
    });
    let role = json!({"type": "string", "enum": EDITABLE_ROLES});
    vec![
        tool(
            "get_outline",
            "Headings tree with block ids, plus counts of blocks by role. Start here to understand the document.",
            json!({}),
            &[],
        ),
        tool(
            "get_blocks",
            "Read blocks with their text, role and style. Either give `ids`, or `start` (0-based position in reading order) and `count` (max 50).",
            json!({
                "ids": {"type": "array", "items": {"type": "integer"}},
                "start": {"type": "integer"},
                "count": {"type": "integer"}
            }),
            &[],
        ),
        tool(
            "find_text",
            "Find blocks containing a phrase (case-insensitive). Returns ids and snippets.",
            json!({"query": {"type": "string"}, "max": {"type": "integer"}}),
            &["query"],
        ),
        tool(
            "get_page_setup",
            "Page size, orientation, margins, columns, gutter, facing pages and bleed.",
            json!({}),
            &[],
        ),
        tool(
            "get_styles",
            "The style sheet: template name and the paragraph style for each role.",
            json!({}),
            &[],
        ),
        tool(
            "get_layout_stats",
            "Current layout: page count, overset text, widows, orphans and stranded headings (as laid out before any changes proposed in this turn).",
            json!({}),
            &[],
        ),
        tool(
            "set_role",
            "Change a block's role (heading level, paragraph, list item, quote, caption, code).",
            json!({
                "id": {"type": "integer"},
                "role": role,
                "level": {"type": "integer", "description": "Heading level 1-6 or list level 1-9."},
                "ordered": {"type": "boolean", "description": "Numbered list item."}
            }),
            &["id", "role"],
        ),
        tool(
            "set_text",
            "Replace the text of a block. Only when the user asks for wording changes.",
            json!({"id": {"type": "integer"}, "runs": runs}),
            &["id", "runs"],
        ),
        tool(
            "insert_block",
            "Insert a new block after (or before) an existing block. Only when the user asks for new content.",
            json!({
                "after_id": {"type": "integer"},
                "before_id": {"type": "integer"},
                "role": role,
                "level": {"type": "integer"},
                "ordered": {"type": "boolean"},
                "runs": runs
            }),
            &["role", "runs"],
        ),
        tool(
            "delete_block",
            "Delete a block. Only when the user asks to remove content.",
            json!({"id": {"type": "integer"}}),
            &["id"],
        ),
        tool(
            "move_block",
            "Move a block to just after (or before) another block in the same story.",
            json!({
                "id": {"type": "integer"},
                "after_id": {"type": "integer"},
                "before_id": {"type": "integer"}
            }),
            &["id"],
        ),
        tool(
            "set_block_style",
            "Apply a named custom paragraph style to a block, or null to use its role's style.",
            json!({"id": {"type": "integer"}, "style": {"type": ["string", "null"]}}),
            &["id", "style"],
        ),
        tool(
            "set_page_size",
            "Change the page size: a preset name (\"A4\", \"Letter\", \"A5\", \"6 × 9 in\") or width and height, optionally an orientation. Margins are kept.",
            json!({
                "preset": {"type": "string"},
                "width": length.clone(),
                "height": length.clone(),
                "orientation": {"type": "string", "enum": ["portrait", "landscape"]}
            }),
            &[],
        ),
        tool(
            "set_margins",
            "Set page margins. `inside`/`outside` are left/right on single pages. Omitted sides stay the same; `all` sets every side.",
            json!({
                "all": length.clone(),
                "top": length.clone(),
                "bottom": length.clone(),
                "inside": length.clone(),
                "outside": length.clone()
            }),
            &[],
        ),
        tool(
            "set_columns",
            "Set the number of text columns (1-6) and optionally the gutter.",
            json!({"count": {"type": "integer"}, "gutter": length.clone()}),
            &["count"],
        ),
        tool(
            "set_body_size",
            "Set the body text size in points; every style scales proportionally (headings, spacing, indents).",
            json!({"pt": {"type": "number"}}),
            &["pt"],
        ),
        tool(
            "set_style",
            "Change properties of a role's paragraph style. Prefer this over local formatting.",
            json!({
                "target": {"type": "string", "enum": STYLE_TARGETS},
                "font_size": length.clone(),
                "leading": length.clone(),
                "space_before": length.clone(),
                "space_after": length.clone(),
                "first_line_indent": length.clone(),
                "left_indent": length.clone(),
                "align": {"type": "string", "enum": ["left", "justify", "center", "right"]},
                "family": {"type": "string", "enum": ["serif", "sans", "mono"]},
                "bold": {"type": "boolean"},
                "italic": {"type": "boolean"},
                "hyphenate": {"type": "boolean"},
                "keep_with_next": {"type": "boolean"},
                "widows": {"type": "integer"},
                "orphans": {"type": "integer"}
            }),
            &["target"],
        ),
        tool(
            "apply_template",
            "Apply a design template: Book, Report, Newsletter or Academic. Replaces the role styles (custom styles are kept) and adjusts columns.",
            json!({
                "name": {"type": "string", "enum": templates::TEMPLATES},
                "base_pt": {"type": "number", "description": "Body size; defaults to the template's suggestion."}
            }),
            &["name"],
        ),
        tool(
            "set_meta",
            "Set document title, author or language (BCP 47 tag).",
            json!({
                "title": {"type": "string"},
                "author": {"type": "string"},
                "language": {"type": "string"}
            }),
            &[],
        ),
    ]
}

/// Executes tools against a scratch copy of the document.
pub struct Session<'a> {
    pub scratch: Document,
    pub facts: &'a LayoutFacts,
    pub cmds: Vec<Command>,
    pub changes: Vec<String>,
}

type ToolResult = Result<String, String>;

fn int(v: &Value, key: &str) -> Result<i64, String> {
    v[key]
        .as_i64()
        .ok_or_else(|| format!("`{key}` must be an integer"))
}

fn opt_int(v: &Value, key: &str) -> Option<i64> {
    v.get(key).and_then(Value::as_i64)
}

fn length(v: &Value, key: &str) -> Result<Option<Pt>, String> {
    match v.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => Ok(n.as_f64().map(Pt)),
        Some(Value::String(s)) => parse_length(s, Unit::Pt)
            .map(Some)
            .map_err(|e| format!("`{key}`: {e}")),
        _ => Err(format!("`{key}` must be a length")),
    }
}

fn snippet(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        format!("{}…", text.chars().take(max).collect::<String>())
    }
}

fn short(text: &str) -> String {
    snippet(&text.split_whitespace().collect::<Vec<_>>().join(" "), 40)
}

fn runs_from(v: &Value) -> Result<Vec<Run>, String> {
    let arr = v["runs"].as_array().ok_or("`runs` must be an array")?;
    arr.iter()
        .map(|r| {
            let text = r["text"].as_str().ok_or("each run needs `text`")?;
            Ok(Run {
                text: text.to_string(),
                emphasis: Emphasis {
                    bold: r["bold"].as_bool().unwrap_or(false),
                    italic: r["italic"].as_bool().unwrap_or(false),
                    underline: r["underline"].as_bool().unwrap_or(false),
                    ..Emphasis::default()
                },
                link: r["link"].as_str().map(str::to_string),
                ..Run::default()
            })
        })
        .collect()
}

fn role_from(v: &Value) -> Result<Role, String> {
    let level = opt_int(v, "level");
    Ok(match v["role"].as_str().unwrap_or("") {
        "heading" => {
            let l = level.unwrap_or(1);
            if !(1..=6).contains(&l) {
                return Err("heading level must be 1-6".into());
            }
            Role::Heading(l as u8)
        }
        "paragraph" => Role::Paragraph,
        "list_item" => Role::ListItem {
            level: level.unwrap_or(1).clamp(1, 9) as u8,
            ordered: v["ordered"].as_bool().unwrap_or(false),
        },
        "quote" => Role::BlockQuote,
        "caption" => Role::Caption,
        "code" => Role::Code,
        other => {
            return Err(format!(
                "role must be one of {EDITABLE_ROLES:?}, not \"{other}\""
            ))
        }
    })
}

fn style_json(s: &ParagraphStyle) -> Value {
    json!({
        "family": format!("{:?}", s.family).to_lowercase(),
        "font_size_pt": round(s.font_size.0),
        "leading_pt": round(s.leading.0),
        "space_before_pt": round(s.space_before.0),
        "space_after_pt": round(s.space_after.0),
        "first_line_indent_pt": round(s.first_line_indent.0),
        "left_indent_pt": round(s.left_indent.0),
        "align": format!("{:?}", s.align).to_lowercase(),
        "bold": s.bold,
        "italic": s.italic,
        "hyphenate": s.hyphenate,
        "keep_with_next": s.keep_with_next,
        "widows": s.widows,
        "orphans": s.orphans,
    })
}

fn round(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn scale_style(s: &mut ParagraphStyle, k: f64) {
    for p in [
        &mut s.font_size,
        &mut s.leading,
        &mut s.space_before,
        &mut s.space_after,
        &mut s.first_line_indent,
        &mut s.left_indent,
        &mut s.right_indent,
    ] {
        *p = Pt(p.0 * k);
    }
}

impl<'a> Session<'a> {
    pub fn new(doc: &Document, facts: &'a LayoutFacts) -> Session<'a> {
        Session {
            scratch: doc.clone(),
            facts,
            cmds: Vec::new(),
            changes: Vec::new(),
        }
    }

    /// Run a tool; `Err` is returned to the model as an error tool result.
    pub fn run(&mut self, name: &str, input: &Value) -> ToolResult {
        match name {
            "get_outline" => Ok(self.outline()),
            "get_blocks" => self.get_blocks(input),
            "find_text" => self.find_text(input),
            "get_page_setup" => Ok(self.page_setup()),
            "get_styles" => Ok(self.styles()),
            "get_layout_stats" => Ok(self.layout_stats()),
            "set_role" => self.set_role(input),
            "set_text" => self.set_text(input),
            "insert_block" => self.insert_block(input),
            "delete_block" => self.delete_block(input),
            "move_block" => self.move_block(input),
            "set_block_style" => self.set_block_style(input),
            "set_page_size" => self.set_page_size(input),
            "set_margins" => self.set_margins(input),
            "set_columns" => self.set_columns(input),
            "set_body_size" => self.set_body_size(input),
            "set_style" => self.set_style(input),
            "apply_template" => self.apply_template(input),
            "set_meta" => self.set_meta(input),
            other => Err(format!("unknown tool `{other}`")),
        }
    }

    /// Apply to the scratch copy and record it.
    fn edit(&mut self, cmd: Command, change: String) -> Result<Command, String> {
        let inverse = cmd.clone().apply(&mut self.scratch).map_err(|e| e.0)?;
        self.cmds.push(cmd);
        self.changes.push(change);
        Ok(inverse)
    }

    fn block(&self, v: &Value, key: &str) -> Result<(BlockId, pm_model::doc::Block), String> {
        let id = BlockId(int(v, key)?.max(0) as u64);
        self.scratch
            .block(id)
            .cloned()
            .map(|b| (id, b))
            .ok_or_else(|| format!("no block with id {}", id.0))
    }

    fn all_blocks(&self) -> impl Iterator<Item = (pm_model::doc::StoryId, &pm_model::doc::Block)> {
        self.scratch
            .stories
            .iter()
            .flat_map(|s| s.blocks.iter().map(move |b| (s.id, b)))
    }

    fn outline(&self) -> String {
        let mut headings = Vec::new();
        let mut counts = std::collections::BTreeMap::<String, usize>::new();
        for (_, b) in self.all_blocks() {
            *counts.entry(b.role.label()).or_default() += 1;
            if let Role::Heading(l) = b.role {
                headings.push(json!({"id": b.id.0, "level": l, "text": snippet(&b.text(), 120)}));
            }
        }
        json!({
            "title": self.scratch.meta.title,
            "blocks": self.all_blocks().count(),
            "words": self.scratch.word_count(),
            "counts_by_role": counts,
            "headings": headings,
        })
        .to_string()
    }

    fn block_json(&self, index: usize, b: &pm_model::doc::Block) -> Value {
        let (role, level, ordered) = role_name(b.role);
        let mut v = json!({
            "id": b.id.0,
            "index": index,
            "role": role,
            "text": snippet(&b.text(), 1500),
        });
        if let Some(l) = level {
            v["level"] = json!(l);
        }
        if let Some(o) = ordered {
            v["ordered"] = json!(o);
        }
        if let Some(s) = &b.style {
            v["style"] = json!(s);
        }
        let formatted = b
            .runs
            .iter()
            .any(|r| r.emphasis != Emphasis::default() || r.link.is_some() || r.note.is_some());
        if formatted && b.runs.len() <= 40 {
            v["runs"] = Value::Array(
                b.runs
                    .iter()
                    .map(|r| {
                        let mut o = json!({"text": r.text});
                        if r.emphasis.bold {
                            o["bold"] = json!(true);
                        }
                        if r.emphasis.italic {
                            o["italic"] = json!(true);
                        }
                        if let Some(l) = &r.link {
                            o["link"] = json!(l);
                        }
                        if r.note.is_some() {
                            o["footnote_ref"] = json!(true);
                        }
                        o
                    })
                    .collect(),
            );
        }
        v
    }

    fn get_blocks(&self, v: &Value) -> ToolResult {
        let all: Vec<_> = self.all_blocks().map(|(_, b)| b).collect();
        let out: Vec<Value> = if let Some(ids) = v.get("ids").and_then(Value::as_array) {
            let mut out = Vec::new();
            for id in ids.iter().take(50) {
                let id = id.as_u64().ok_or("ids must be integers")?;
                match all.iter().position(|b| b.id.0 == id) {
                    Some(i) => out.push(self.block_json(i, all[i])),
                    None => out.push(json!({"id": id, "error": "no such block"})),
                }
            }
            out
        } else {
            let start = opt_int(v, "start").unwrap_or(0).max(0) as usize;
            let count = opt_int(v, "count").unwrap_or(20).clamp(1, 50) as usize;
            all.iter()
                .enumerate()
                .skip(start)
                .take(count)
                .map(|(i, b)| self.block_json(i, b))
                .collect()
        };
        Ok(json!({"total_blocks": all.len(), "blocks": out}).to_string())
    }

    fn find_text(&self, v: &Value) -> ToolResult {
        let q = v["query"]
            .as_str()
            .ok_or("`query` is required")?
            .to_lowercase();
        if q.trim().is_empty() {
            return Err("empty query".into());
        }
        let max = opt_int(v, "max").unwrap_or(20).clamp(1, 100) as usize;
        let mut hits = Vec::new();
        for (_, b) in self.all_blocks() {
            let t = b.text();
            let lower = t.to_lowercase();
            if let Some(pos) = lower.find(&q) {
                let start = lower[..pos]
                    .char_indices()
                    .rev()
                    .nth(40)
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                // Lower-casing can change byte lengths; snippet from the lowered text.
                let snip: String = lower[start..]
                    .chars()
                    .take(q.chars().count() + 80)
                    .collect();
                hits.push(json!({"id": b.id.0, "role": role_name(b.role).0, "snippet": snip}));
                if hits.len() >= max {
                    break;
                }
            }
        }
        Ok(json!({"matches": hits}).to_string())
    }

    fn page_setup(&self) -> String {
        let s = &self.scratch.setup;
        let preset = pm_model::page::builtin_presets()
            .into_iter()
            .find(|p| {
                let z = p.size();
                ((z.width.0 - s.size.width.0).abs() < 0.5
                    && (z.height.0 - s.size.height.0).abs() < 0.5)
                    || ((z.width.0 - s.size.height.0).abs() < 0.5
                        && (z.height.0 - s.size.width.0).abs() < 0.5)
            })
            .map(|p| p.name);
        let len = |p: Pt| json!({"pt": round(p.0), "mm": round(p.to_mm()), "in": round(p.to_in())});
        json!({
            "preset": preset,
            "width": len(s.size.width),
            "height": len(s.size.height),
            "orientation": if s.size.width > s.size.height { "landscape" } else { "portrait" },
            "facing_pages": s.facing_pages,
            "margins": {
                "top": len(s.margins.top),
                "bottom": len(s.margins.bottom),
                "inside": len(s.margins.left),
                "outside": len(s.margins.right),
            },
            "columns": s.columns,
            "gutter": len(s.gutter),
            "bleed": len(s.bleed.top),
            "text_width": len(s.size.width - s.margins.left - s.margins.right),
        })
        .to_string()
    }

    fn styles(&self) -> String {
        let st = &self.scratch.styles;
        json!({
            "template": st.template,
            "body": style_json(&st.body),
            "headings": st.headings.iter().map(style_json).collect::<Vec<_>>(),
            "list_item": style_json(&st.list_item),
            "quote": style_json(&st.quote),
            "caption": style_json(&st.caption),
            "code": style_json(&st.code),
            "footnote": style_json(&st.footnote),
            "table_cell": style_json(&st.table_cell),
            "custom_styles": st.custom.iter().map(|c| c.name.clone()).collect::<Vec<_>>(),
        })
        .to_string()
    }

    fn layout_stats(&self) -> String {
        let mut v = serde_json::to_value(self.facts).unwrap_or_default();
        if let Some(bp) = v.get_mut("block_pages") {
            // Large documents: keep the answer small.
            if bp.as_array().is_some_and(|a| a.len() > 200) {
                *bp = json!("omitted (more than 200 blocks)");
            }
        }
        if !self.cmds.is_empty() {
            v["note"] = json!("These stats are from before the changes proposed in this turn.");
        }
        v.to_string()
    }

    fn set_role(&mut self, v: &Value) -> ToolResult {
        let (id, b) = self.block(v, "id")?;
        let role = role_from(v)?;
        if matches!(b.role, Role::Table | Role::Figure | Role::PageBreak) {
            return Err(format!(
                "block {} is a {}; its role cannot change",
                id.0,
                b.role.label()
            ));
        }
        if b.role == role {
            return Ok(format!("block {} is already {}", id.0, role.label()));
        }
        self.edit(
            Command::SetRole { block: id, role },
            format!(
                "{} → {}: \"{}\"",
                b.role.label(),
                role.label(),
                short(&b.text())
            ),
        )?;
        Ok(format!("ok: block {} is now {}", id.0, role.label()))
    }

    fn set_text(&mut self, v: &Value) -> ToolResult {
        let (id, b) = self.block(v, "id")?;
        if b.table.is_some() || b.role == Role::PageBreak {
            return Err("this block has no editable text".into());
        }
        let runs = runs_from(v)?;
        let mut kept_notes: Vec<Run> = b
            .runs
            .iter()
            .filter(|r| r.note.is_some())
            .cloned()
            .collect();
        let mut new_runs = runs;
        // Footnote references are kept (appended) so notes are never orphaned.
        new_runs.append(&mut kept_notes);
        self.edit(
            Command::SetRuns {
                block: id,
                runs: new_runs,
            },
            format!("Edited text of \"{}\"", short(&b.text())),
        )?;
        Ok(format!("ok: text of block {} replaced", id.0))
    }

    fn anchor(&self, v: &Value) -> Result<(pm_model::doc::StoryId, usize), String> {
        let key = if v.get("after_id").is_some_and(|x| !x.is_null()) {
            "after_id"
        } else if v.get("before_id").is_some_and(|x| !x.is_null()) {
            "before_id"
        } else {
            return Err("give `after_id` or `before_id`".into());
        };
        let id = BlockId(int(v, key)?.max(0) as u64);
        for s in &self.scratch.stories {
            if let Some(i) = s.blocks.iter().position(|b| b.id == id) {
                return Ok((s.id, if key == "after_id" { i + 1 } else { i }));
            }
        }
        Err(format!("no block with id {}", id.0))
    }

    fn insert_block(&mut self, v: &Value) -> ToolResult {
        let (story, index) = self.anchor(v)?;
        let role = role_from(v)?;
        let runs = runs_from(v)?;
        let text: String = runs.iter().map(|r| r.text.as_str()).collect();
        let block = pm_model::doc::Block::new(BlockId(0), role, runs);
        let inv = self.edit(
            Command::Insert {
                story,
                index,
                block: Box::new(block),
            },
            format!("Inserted {}: \"{}\"", role.label(), short(&text)),
        )?;
        let new_id = match inv {
            Command::Delete { block } => block.0,
            _ => 0,
        };
        Ok(format!("ok: inserted block {new_id}"))
    }

    fn delete_block(&mut self, v: &Value) -> ToolResult {
        let (id, b) = self.block(v, "id")?;
        self.edit(
            Command::Delete { block: id },
            format!("Deleted {} \"{}\"", b.role.label(), short(&b.text())),
        )?;
        Ok(format!("ok: block {} deleted", id.0))
    }

    fn move_block(&mut self, v: &Value) -> ToolResult {
        let (id, b) = self.block(v, "id")?;
        let (story, mut index) = self.anchor(v)?;
        let s = self
            .scratch
            .stories
            .iter()
            .find(|s| s.id == story)
            .ok_or("story not found")?;
        let cur = s
            .blocks
            .iter()
            .position(|x| x.id == id)
            .ok_or("blocks must be in the same story")?;
        // `Move` removes first, then inserts.
        if cur < index {
            index -= 1;
        }
        if cur == index {
            return Ok("block is already there".into());
        }
        self.edit(
            Command::Move {
                block: id,
                to: index,
            },
            format!("Moved \"{}\"", short(&b.text())),
        )?;
        Ok(format!("ok: block {} moved", id.0))
    }

    fn set_block_style(&mut self, v: &Value) -> ToolResult {
        let (id, b) = self.block(v, "id")?;
        let style = v["style"].as_str().map(str::to_string);
        if let Some(n) = &style {
            if self.scratch.styles.named(n).is_none() {
                return Err(format!("no custom style named \"{n}\"; see get_styles"));
            }
        }
        let label = style.clone().unwrap_or_else(|| "role default".into());
        self.edit(
            Command::SetBlockStyle { block: id, style },
            format!("Style of \"{}\" → {label}", short(&b.text())),
        )?;
        Ok("ok".into())
    }

    fn set_page_size(&mut self, v: &Value) -> ToolResult {
        let mut setup = self.scratch.setup.clone();
        let (size, label) = if let Some(name) = v["preset"].as_str() {
            let p = find_preset(name)
                .or_else(|| {
                    let n = name.replace(['x', 'X'], " × ");
                    let n = n.split_whitespace().collect::<Vec<_>>().join(" ");
                    find_preset(&n).or_else(|| find_preset(&format!("{n} in")))
                })
                .ok_or_else(|| format!("unknown page preset \"{name}\""))?;
            (p.size(), p.name)
        } else {
            let w = length(v, "width")?.ok_or("give `preset` or `width` and `height`")?;
            let h = length(v, "height")?.ok_or("give `preset` or `width` and `height`")?;
            let s = PageSize::new(w, h)?;
            (s, format!("{:.1} × {:.1} mm", w.to_mm(), h.to_mm()))
        };
        let size = match v["orientation"].as_str() {
            Some("landscape") => size.oriented(Orientation::Landscape),
            Some("portrait") => size.oriented(Orientation::Portrait),
            _ => size,
        };
        if size.width - setup.margins.left - setup.margins.right < Pt::from_in(1.0) {
            return Err("the current margins leave less than 1 in of text width on that page; set margins first".into());
        }
        setup.size = size;
        self.edit(
            Command::SetSetup(Box::new(setup)),
            format!("Page size → {label}"),
        )?;
        Ok(format!("ok: page size is now {label}"))
    }

    fn set_margins(&mut self, v: &Value) -> ToolResult {
        let mut setup = self.scratch.setup.clone();
        if let Some(a) = length(v, "all")? {
            setup.margins = pm_model::page::Insets::uniform(a);
        }
        for (key, slot) in [
            ("top", &mut setup.margins.top),
            ("bottom", &mut setup.margins.bottom),
            ("inside", &mut setup.margins.left),
            ("outside", &mut setup.margins.right),
        ] {
            if let Some(p) = length(v, key)? {
                *slot = p;
            }
        }
        let m = setup.margins;
        if [m.top, m.bottom, m.left, m.right].iter().any(|p| p.0 < 0.0) {
            return Err("margins cannot be negative".into());
        }
        if setup.size.width - m.left - m.right < Pt::from_in(1.0)
            || setup.size.height - m.top - m.bottom < Pt::from_in(1.0)
        {
            return Err("margins leave less than 1 in of text area".into());
        }
        self.edit(
            Command::SetSetup(Box::new(setup)),
            format!(
                "Margins → top {:.1}, bottom {:.1}, inside {:.1}, outside {:.1} mm",
                m.top.to_mm(),
                m.bottom.to_mm(),
                m.left.to_mm(),
                m.right.to_mm()
            ),
        )?;
        Ok("ok: margins updated".into())
    }

    fn set_columns(&mut self, v: &Value) -> ToolResult {
        let count = int(v, "count")?;
        if !(1..=6).contains(&count) {
            return Err("count must be 1-6".into());
        }
        let mut setup = self.scratch.setup.clone();
        setup.columns = count as u32;
        if let Some(g) = length(v, "gutter")? {
            setup.gutter = g;
        }
        let text_w = setup.size.width - setup.margins.left - setup.margins.right;
        let col = (text_w.0 - setup.gutter.0 * (count as f64 - 1.0)) / count as f64;
        if col < 72.0 {
            return Err("columns would be narrower than 1 in".into());
        }
        self.edit(
            Command::SetSetup(Box::new(setup)),
            format!("Columns → {count}"),
        )?;
        Ok("ok".into())
    }

    fn set_body_size(&mut self, v: &Value) -> ToolResult {
        let pt = v["pt"].as_f64().ok_or("`pt` must be a number")?;
        if !(5.0..=36.0).contains(&pt) {
            return Err("body size must be 5-36 pt".into());
        }
        let mut st = self.scratch.styles.clone();
        let k = pt / st.body.font_size.0.max(1.0);
        for s in std::iter::once(&mut st.body)
            .chain(st.headings.iter_mut())
            .chain([
                &mut st.list_item,
                &mut st.quote,
                &mut st.caption,
                &mut st.code,
                &mut st.footnote,
                &mut st.table_cell,
            ])
            .chain(st.custom.iter_mut().map(|c| &mut c.style))
        {
            scale_style(s, k);
        }
        self.edit(
            Command::SetStyles(Box::new(st)),
            format!("Body size → {pt} pt (all styles scaled)"),
        )?;
        Ok("ok".into())
    }

    fn set_style(&mut self, v: &Value) -> ToolResult {
        let target = v["target"].as_str().ok_or("`target` is required")?;
        let mut st = self.scratch.styles.clone();
        let mut slots: Vec<&mut ParagraphStyle> = match target {
            "body" => vec![&mut st.body],
            "all_headings" => st.headings.iter_mut().collect(),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let i = target[1..].parse::<usize>().unwrap() - 1;
                vec![&mut st.headings[i]]
            }
            "list_item" => vec![&mut st.list_item],
            "quote" => vec![&mut st.quote],
            "caption" => vec![&mut st.caption],
            "code" => vec![&mut st.code],
            "footnote" => vec![&mut st.footnote],
            "table_cell" => vec![&mut st.table_cell],
            other => return Err(format!("unknown style target \"{other}\"")),
        };
        let mut changed = Vec::new();
        for (key, get) in [
            ("font_size", 0usize),
            ("leading", 1),
            ("space_before", 2),
            ("space_after", 3),
            ("first_line_indent", 4),
            ("left_indent", 5),
        ] {
            if let Some(p) = length(v, key)? {
                if p.0 < 0.0 || p.0 > 400.0 {
                    return Err(format!("`{key}` out of range"));
                }
                if key == "font_size" && p.0 < 4.0 {
                    return Err("font_size must be at least 4 pt".into());
                }
                for s in slots.iter_mut() {
                    let f = match get {
                        0 => &mut s.font_size,
                        1 => &mut s.leading,
                        2 => &mut s.space_before,
                        3 => &mut s.space_after,
                        4 => &mut s.first_line_indent,
                        _ => &mut s.left_indent,
                    };
                    *f = p;
                }
                changed.push(format!("{key} {:.1} pt", p.0));
            }
        }
        if let Some(a) = v["align"].as_str() {
            let align = match a {
                "left" => Align::Left,
                "justify" => Align::Justify,
                "center" => Align::Center,
                "right" => Align::Right,
                _ => return Err("align must be left, justify, center or right".into()),
            };
            slots.iter_mut().for_each(|s| s.align = align);
            changed.push(format!("align {a}"));
        }
        if let Some(f) = v["family"].as_str() {
            let family = match f {
                "serif" => Family::Serif,
                "sans" => Family::Sans,
                "mono" => Family::Mono,
                _ => return Err("family must be serif, sans or mono".into()),
            };
            slots.iter_mut().for_each(|s| s.family = family);
            changed.push(format!("family {f}"));
        }
        for key in ["bold", "italic", "hyphenate", "keep_with_next"] {
            if let Some(b) = v[key].as_bool() {
                for s in slots.iter_mut() {
                    match key {
                        "bold" => s.bold = b,
                        "italic" => s.italic = b,
                        "hyphenate" => s.hyphenate = b,
                        _ => s.keep_with_next = b,
                    }
                }
                changed.push(format!("{key} {b}"));
            }
        }
        for key in ["widows", "orphans"] {
            if let Some(n) = opt_int(v, key) {
                let n = n.clamp(1, 5) as u8;
                for s in slots.iter_mut() {
                    if key == "widows" {
                        s.widows = n;
                    } else {
                        s.orphans = n;
                    }
                }
                changed.push(format!("{key} {n}"));
            }
        }
        if changed.is_empty() {
            return Err("no style properties given".into());
        }
        let text = format!("Style {target}: {}", changed.join(", "));
        self.edit(Command::SetStyles(Box::new(st)), text.clone())?;
        Ok(format!("ok: {text}"))
    }

    fn apply_template(&mut self, v: &Value) -> ToolResult {
        let name = v["name"].as_str().ok_or("`name` is required")?;
        let canon = templates::canonical(name)
            .ok_or_else(|| format!("unknown template; use one of {:?}", templates::TEMPLATES))?;
        let base = v["base_pt"]
            .as_f64()
            .unwrap_or_else(|| templates::default_base_pt(canon));
        let mut st = templates::stylesheet(canon, base).ok_or("unknown template")?;
        st.custom = self.scratch.styles.custom.clone();
        st.char_styles = self.scratch.styles.char_styles.clone();
        let setup = templates::setup_for(canon, &self.scratch.setup);
        let cols = setup.columns;
        self.edit(
            Command::SetStyles(Box::new(st)),
            format!("Template → {canon}, body {base} pt"),
        )?;
        if setup != self.scratch.setup {
            self.edit(
                Command::SetSetup(Box::new(setup)),
                format!("Columns → {cols} for {canon}"),
            )?;
        }
        Ok(format!(
            "ok: applied {canon} at {base} pt with {cols} column(s)"
        ))
    }

    fn set_meta(&mut self, v: &Value) -> ToolResult {
        let mut meta = self.scratch.meta.clone();
        let mut changed = Vec::new();
        if let Some(t) = v["title"].as_str() {
            meta.title = t.to_string();
            changed.push("title");
        }
        if let Some(a) = v["author"].as_str() {
            meta.author = a.to_string();
            changed.push("author");
        }
        if let Some(l) = v["language"].as_str() {
            meta.language = l.to_string();
            changed.push("language");
        }
        if changed.is_empty() {
            return Err("nothing to set".into());
        }
        self.edit(
            Command::SetMeta(Box::new(meta)),
            format!("Document {}", changed.join(", ")),
        )?;
        Ok("ok".into())
    }
}
