//! LLM semantic pass (IMP-21 … IMP-24, IMP-26, IMP-27; research §4.5).
//!
//! The importers' rules produce a document; this pass sends compact block
//! descriptions (ID, preview, layout features) and asks only for labels and
//! links by ID. Output is validated so nothing is dropped, duplicated or
//! rewritten; a batch that fails falls back to the rules result.

mod apply;
mod describe;
mod validate;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use pm_model::doc::{BlockId, Document, Role};
use pm_model::edit::Command;
use pm_model::import::ImportReport;
use serde::Serialize;
use sha2::{Digest, Sha256};

pub use apply::{build_command, join_runs, ChangeSummary, LOW_CONFIDENCE};
pub use describe::{
    describe, describe_with_budget, preview, render_line, role_name, BlockDesc, PageBatch,
    DEFAULT_BATCH_TOKENS, PREVIEW_HEAD, PREVIEW_TAIL,
};
pub use validate::{output_schema, validate, BatchLabels, Label, ROLE_NAMES};

use crate::config::{price, AiConfig};
use crate::error::AiError;
use crate::provider::{Message, Provider, Request, Response};

/// Bump when the prompt or schema changes, so cached answers are not reused.
const PROMPT_VERSION: &str = "semantic-v1";
/// Expected output tokens per labelled block.
const OUTPUT_TOKENS_PER_BLOCK: usize = 30;

const SYSTEM_PROMPT: &str = "\
You label the structure of a document that was imported from a PDF, Word or text file \
into a desktop-publishing app. The importer's rules already assigned a role to every \
block; your job is to correct roles, reading order and links where the rules got them \
wrong.

Each input line describes one block: [id], source page (pN), bounding box in source \
points (x,y,width,height; y grows downwards), the current role, the importer's \
confidence, font features from the source, character count, an optional FLAG explaining \
why the importer was unsure, and a text preview (long blocks show the start, \" … \", \
then the end).

Rules:
- You only label. Never output, rewrite, summarise or invent text. Refer to blocks by id.
- Label every block id in the batch exactly once in `blocks`. Do not label the context line.
- Roles: heading (level 1-6, by visual hierarchy: size, weight, numbering like \"2.1\"), \
paragraph, list_item (level 1-9, ordered true for numbers/letters), quote, caption, code, \
table, figure, page_break. table, figure and page_break blocks keep their role; no other \
block may become one of them.
- caption_for: for a caption, the id of the figure or table it describes (else null).
- reading_order: only for pages whose blocks are out of order (e.g. two columns read \
across, a sidebar in the middle of a paragraph). Give every block id of that page, in \
the correct order. Leave the array empty when the order is fine.
- merge_with_next: ids of blocks whose paragraph continues in the next block (split \
across a page or column break: no final punctuation, next block starts mid-sentence).
- drop_as_furniture: running heads, running feet and page numbers that repeat on pages \
and are not body content.
- confidence: 0-1, your confidence in the role. Use below 0.6 when unsure so a person \
reviews it.
Keep the importer's role when it is right; most blocks need no change.";

/// Options for [`run_semantic_pass`].
#[derive(Debug, Clone, PartialEq)]
pub struct SemanticOptions {
    /// Cache answers here, keyed by a hash of the batch description and model.
    pub cache_dir: Option<PathBuf>,
    /// Estimated input tokens per batch.
    pub batch_tokens: usize,
    /// Re-run a batch on the strong model when its average confidence is below this.
    pub escalate_below: f32,
}

impl Default for SemanticOptions {
    fn default() -> Self {
        SemanticOptions {
            cache_dir: None,
            batch_tokens: DEFAULT_BATCH_TOKENS,
            escalate_below: 0.55,
        }
    }
}

/// Progress callback payload. Return `false` from the callback to cancel.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub batch: usize,
    pub batches: usize,
    pub message: String,
}

/// Outcome of the pass: apply `command` as one undo step.
#[derive(Debug, Clone, PartialEq)]
pub struct SemanticResult {
    /// A `Command::Batch` (empty when nothing changes).
    pub command: Command,
    pub summary: ChangeSummary,
    /// Validated labels per successful batch.
    pub labels: Vec<BatchLabels>,
}

/// Cost estimate shown before running (IMP-24).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Estimate {
    pub batches: usize,
    pub blocks: usize,
    pub input_tokens: usize,
    pub output_tokens: usize,
    pub usd: f64,
}

/// Estimate tokens and cost of the semantic pass on the fast model.
pub fn estimate(doc: &Document, report: &ImportReport, cfg: &AiConfig) -> Estimate {
    let batches = describe(doc, report);
    let system_tokens = SYSTEM_PROMPT.len().div_ceil(3) + output_schema().to_string().len() / 3;
    let blocks: usize = batches.iter().map(|b| b.blocks.len()).sum();
    let input_tokens: usize = batches.iter().map(|b| b.est_tokens + system_tokens).sum();
    let output_tokens = blocks * OUTPUT_TOKENS_PER_BLOCK + batches.len() * 50;
    let p = price(
        &cfg.fast_model,
        (input_tokens / batches.len().max(1)) as u64,
    );
    Estimate {
        batches: batches.len(),
        blocks,
        input_tokens,
        output_tokens,
        usd: (input_tokens as f64 * p.input + output_tokens as f64 * p.output) / 1e6,
    }
}

/// IMP-27: exactly what leaves the machine, for the consent dialog.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PrivacySummary {
    pub destination: String,
    pub model: String,
    pub blocks: usize,
    pub pages: usize,
    /// Characters of text preview sent (out of `total_chars` in the document).
    pub preview_chars: usize,
    pub total_chars: usize,
    pub images: bool,
    pub text: String,
}

impl std::fmt::Display for PrivacySummary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

pub fn privacy_summary(doc: &Document, report: &ImportReport, cfg: &AiConfig) -> PrivacySummary {
    let batches = describe(doc, report);
    let blocks: usize = batches.iter().map(|b| b.blocks.len()).sum();
    let mut pages: Vec<u32> = batches
        .iter()
        .flat_map(|b| b.blocks.iter().filter_map(|d| d.page))
        .collect();
    pages.sort_unstable();
    pages.dedup();
    let preview_chars: usize = batches.iter().map(|b| b.preview_chars()).sum();
    let total_chars: usize = batches
        .iter()
        .flat_map(|b| b.blocks.iter().map(|d| d.chars))
        .sum();
    let destination = cfg
        .base_url
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/')
        .to_string();
    let images = cfg.send_images;
    let pct = (preview_chars * 100).checked_div(total_chars).unwrap_or(0);
    let text = format!(
        "To improve headings, lists and reading order, the following will be sent to \
         {destination} (model {model}):\n\
         • a text preview of each of {blocks} blocks — up to the first {PREVIEW_HEAD} and \
         last {PREVIEW_TAIL} characters of each, {preview_chars} characters in total \
         (about {pct}% of the text);\n\
         • layout features: page numbers, block positions and sizes, font names and sizes \
         from the source, and the importer's current labels;\n\
         • {img}\n\
         Nothing else from your computer is sent. The model returns labels only; it never \
         changes your text. Answers are cached locally so the same file is not sent twice.",
        model = cfg.fast_model,
        img = if images {
            "page thumbnails (images of the source pages)."
        } else {
            "no images or page thumbnails."
        },
    );
    PrivacySummary {
        destination,
        model: cfg.fast_model.clone(),
        blocks,
        pages: pages.len(),
        preview_chars,
        total_chars,
        images,
        text,
    }
}

/// IMP-26: rules-only result when no AI is configured.
pub fn rules_only(report: &ImportReport) -> SemanticResult {
    let mut summary = ChangeSummary {
        low_confidence: report.flags.iter().map(|f| f.block).collect(),
        ..ChangeSummary::default()
    };
    summary.notes.push(
        "Rules-only mode: headings, lists and reading order come from the importer's \
         rules alone, so accuracy is lower on complex PDFs. Add an API key in \
         Settings › AI to enable AI structure detection."
            .into(),
    );
    SemanticResult {
        command: Command::Batch(Vec::new()),
        summary,
        labels: Vec::new(),
    }
}

fn cache_key(model: &str, batch: &PageBatch) -> String {
    let mut h = Sha256::new();
    h.update(PROMPT_VERSION.as_bytes());
    h.update([0]);
    h.update(model.as_bytes());
    h.update([0]);
    h.update(batch.text.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

fn cache_path(dir: &Path, key: &str) -> PathBuf {
    dir.join(format!("{key}.json"))
}

fn cache_get(dir: Option<&Path>, key: &str) -> Option<String> {
    std::fs::read_to_string(cache_path(dir?, key)).ok()
}

fn cache_put(dir: Option<&Path>, key: &str, text: &str) {
    if let Some(dir) = dir {
        // Cache failures are not fatal.
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(cache_path(dir, key), text);
    }
}

fn request(cfg: &AiConfig, model: &str, messages: Vec<Message>, blocks: usize) -> Request {
    Request {
        model: model.to_string(),
        system: SYSTEM_PROMPT.to_string(),
        messages,
        tools: Vec::new(),
        max_tokens: (2000 + blocks * 60).min(32_000) as u32,
        json_schema: Some(output_schema()),
        effort: Some(cfg.tagging_effort.clone()),
        cache_system: true,
        cache_conversation: false,
        refusal_fallback: cfg.refusal_fallback,
        server_tools: Vec::new(),
    }
}

struct Attempt {
    result: Result<BatchLabels, Vec<String>>,
    text: String,
}

struct Ctx<'a> {
    provider: &'a dyn Provider,
    cfg: &'a AiConfig,
    current: &'a HashMap<BlockId, Role>,
    summary: &'a mut ChangeSummary,
}

impl Ctx<'_> {
    fn call(&mut self, req: &Request) -> Result<Response, AiError> {
        let r = self.provider.complete(req)?;
        self.summary.api_calls += 1;
        self.summary.usd += r.cost_usd();
        Ok(r)
    }

    /// One model call, plus one retry with the validation errors appended.
    fn label(&mut self, batch: &PageBatch, model: &str) -> Result<Attempt, AiError> {
        let mut messages = vec![Message::user_text(batch.text.clone())];
        let mut last = None;
        for _ in 0..2 {
            let req = request(self.cfg, model, messages.clone(), batch.blocks.len());
            let resp = match self.call(&req) {
                Ok(r) => r,
                // A refusal is a failed attempt for this batch, not for the whole pass.
                Err(AiError::Refused(m)) => {
                    return Ok(Attempt {
                        result: Err(vec![format!("model declined{m}")]),
                        text: String::new(),
                    })
                }
                Err(e) => return Err(e),
            };
            let text = resp.text();
            let model_used = if resp.model.is_empty() {
                model
            } else {
                resp.model.as_str()
            };
            let result = if resp.stop_reason == "max_tokens" {
                Err(vec!["output was cut off (max_tokens)".to_string()])
            } else {
                validate(&text, batch, self.current, model_used)
            };
            match result {
                Ok(l) => {
                    return Ok(Attempt {
                        result: Ok(l),
                        text,
                    })
                }
                Err(errs) => {
                    messages.push(Message::assistant_text(if text.is_empty() {
                        "{}".to_string()
                    } else {
                        text.clone()
                    }));
                    messages.push(Message::user_text(format!(
                        "Your answer failed validation:\n- {}\nReturn the corrected JSON for \
                         the same batch. Label every block id exactly once and only use ids \
                         from the batch.",
                        errs.join("\n- ")
                    )));
                    last = Some(Attempt {
                        result: Err(errs),
                        text,
                    });
                }
            }
        }
        Ok(last.expect("two attempts made"))
    }
}

/// Run the semantic pass. Blocking: call it on a worker thread. `progress` is
/// called before each batch and once at the end; returning `false` cancels with
/// [`AiError::Cancelled`] (nothing is applied — the document is never touched).
pub fn run_semantic_pass(
    provider: &dyn Provider,
    cfg: &AiConfig,
    doc: &Document,
    report: &ImportReport,
    opts: &SemanticOptions,
    progress: &dyn Fn(Progress) -> bool,
) -> Result<SemanticResult, AiError> {
    let batches = describe_with_budget(doc, report, opts.batch_tokens);
    let current: HashMap<BlockId, Role> = doc
        .stories
        .iter()
        .flat_map(|s| s.blocks.iter())
        .map(|b| (b.id, b.role))
        .collect();
    let mut summary = ChangeSummary::default();
    let mut labels = Vec::new();
    let total = batches.len();
    let cache_dir = opts.cache_dir.as_deref();

    for batch in &batches {
        let (first, last) = batch.pages();
        let pages = match (first, last) {
            (Some(a), Some(b)) if a != b => format!("pages {a}–{b}"),
            (Some(a), _) => format!("page {a}"),
            _ => format!("part {}", batch.index + 1),
        };
        if !progress(Progress {
            batch: batch.index,
            batches: total,
            message: format!("Analysing {pages} ({} of {total})", batch.index + 1),
        }) {
            return Err(AiError::Cancelled);
        }

        // Cache: a strong-model answer is preferred over a fast-model one.
        let cached = [&cfg.strong_model, &cfg.fast_model]
            .into_iter()
            .find_map(|m| {
                let text = cache_get(cache_dir, &cache_key(m, batch))?;
                validate(&text, batch, &current, m).ok()
            });
        if let Some(l) = cached {
            summary.cache_hits += 1;
            labels.push(l);
            continue;
        }

        let mut ctx = Ctx {
            provider,
            cfg,
            current: &current,
            summary: &mut summary,
        };
        let fast = ctx.label(batch, &cfg.fast_model)?;
        let need_strong = match &fast.result {
            Ok(l) => l.average_confidence() < opts.escalate_below,
            Err(_) => true,
        };
        let mut chosen = None;
        if let Ok(l) = &fast.result {
            chosen = Some((l.clone(), cfg.fast_model.clone(), fast.text.clone()));
        }
        if need_strong && cfg.strong_model != cfg.fast_model {
            ctx.summary.escalated_batches.push(batch.index);
            let strong = ctx.label(batch, &cfg.strong_model)?;
            if let Ok(l) = strong.result {
                chosen = Some((l, cfg.strong_model.clone(), strong.text));
            }
        }
        match chosen {
            Some((l, model, text)) => {
                cache_put(cache_dir, &cache_key(&model, batch), &text);
                labels.push(l);
            }
            None => summary.fallback_batches.push(batch.index),
        }
    }
    if !progress(Progress {
        batch: total,
        batches: total,
        message: "Done".into(),
    }) {
        return Err(AiError::Cancelled);
    }

    let (command, mut s) = build_command(doc, &labels);
    s.cache_hits = summary.cache_hits;
    s.api_calls = summary.api_calls;
    s.usd = summary.usd;
    s.escalated_batches = summary.escalated_batches;
    s.fallback_batches = summary.fallback_batches;
    if !s.fallback_batches.is_empty() {
        s.notes.push(format!(
            "{} of {total} parts kept the importer's labels because the AI answer could not \
             be validated.",
            s.fallback_batches.len()
        ));
    }
    Ok(SemanticResult {
        command,
        summary: s,
        labels,
    })
}
