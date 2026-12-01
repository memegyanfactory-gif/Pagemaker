//! Provider abstraction, usage/cost accounting and the scripted mock (AI-05).

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::config::price;
use crate::error::AiError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Speaker {
    User,
    Assistant,
}

/// One message of a conversation. Content blocks are kept as raw JSON so the
/// assistant's blocks (including thinking blocks) are replayed unchanged.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: Speaker,
    pub content: Vec<Value>,
}

impl Message {
    pub fn user_text(text: impl Into<String>) -> Message {
        Message {
            role: Speaker::User,
            content: vec![json!({"type": "text", "text": text.into()})],
        }
    }

    pub fn assistant_text(text: impl Into<String>) -> Message {
        Message {
            role: Speaker::Assistant,
            content: vec![json!({"type": "text", "text": text.into()})],
        }
    }
}

/// A client tool definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

/// A provider-neutral request. [`crate::anthropic`] maps it to the Messages API.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Request {
    pub model: String,
    /// Frozen system prompt (never interpolate per-request data into it).
    pub system: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolDef>,
    pub max_tokens: u32,
    /// JSON schema the final text must follow (structured output).
    pub json_schema: Option<Value>,
    /// `output_config.effort`.
    pub effort: Option<String>,
    /// Cache tools + system prompt (explicit breakpoint on the system block).
    pub cache_system: bool,
    /// Cache the growing conversation (automatic top-level breakpoint).
    pub cache_conversation: bool,
    /// Allow a server-side refusal fallback where the model supports it.
    pub refusal_fallback: bool,
    /// Anthropic-hosted tools sent verbatim (e.g. `web_search_20260209`).
    pub server_tools: Vec<Value>,
}

impl Request {
    /// Rough token estimate of everything sent (≈ 3 characters per token).
    pub fn estimated_input_tokens(&self) -> u64 {
        let mut chars = self.system.len();
        for m in &self.messages {
            chars += m.content.iter().map(|c| c.to_string().len()).sum::<usize>();
        }
        for t in &self.tools {
            chars += t.name.len() + t.description.len() + t.input_schema.to_string().len();
        }
        if let Some(s) = &self.json_schema {
            chars += s.to_string().len();
        }
        (chars as u64).div_ceil(3)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_creation_input_tokens: u64,
    pub cache_read_input_tokens: u64,
}

impl Usage {
    pub fn prompt_tokens(&self) -> u64 {
        self.input_tokens + self.cache_creation_input_tokens + self.cache_read_input_tokens
    }

    /// Cost in USD for `model`.
    pub fn cost_usd(&self, model: &str) -> f64 {
        let p = price(model, self.prompt_tokens());
        (self.input_tokens as f64 * p.input
            + self.cache_creation_input_tokens as f64 * p.cache_write
            + self.cache_read_input_tokens as f64 * p.cache_read
            + self.output_tokens as f64 * p.output)
            / 1_000_000.0
    }

    pub fn add(&mut self, o: &Usage) {
        self.input_tokens += o.input_tokens;
        self.output_tokens += o.output_tokens;
        self.cache_creation_input_tokens += o.cache_creation_input_tokens;
        self.cache_read_input_tokens += o.cache_read_input_tokens;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Response {
    /// Model that produced the message (may be a fallback model).
    pub model: String,
    /// Raw content blocks.
    pub content: Vec<Value>,
    pub stop_reason: String,
    pub usage: Usage,
}

/// A `tool_use` block.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolUse {
    pub id: String,
    pub name: String,
    pub input: Value,
}

impl Response {
    /// Concatenated text blocks.
    pub fn text(&self) -> String {
        self.content
            .iter()
            .filter(|b| b["type"] == "text")
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("")
    }

    pub fn tool_uses(&self) -> Vec<ToolUse> {
        self.content
            .iter()
            .filter(|b| b["type"] == "tool_use")
            .map(|b| ToolUse {
                id: b["id"].as_str().unwrap_or_default().to_string(),
                name: b["name"].as_str().unwrap_or_default().to_string(),
                input: b["input"].clone(),
            })
            .collect()
    }

    pub fn cost_usd(&self) -> f64 {
        self.usage.cost_usd(&self.model)
    }

    /// A text-only response (tests, mocks).
    pub fn text_only(model: &str, text: impl Into<String>) -> Response {
        Response {
            model: model.into(),
            content: vec![json!({"type": "text", "text": text.into()})],
            stop_reason: "end_turn".into(),
            usage: Usage {
                input_tokens: 1000,
                output_tokens: 200,
                ..Usage::default()
            },
        }
    }

    /// A response that calls tools (tests, mocks). `calls` = (id, name, input).
    pub fn tool_calls(model: &str, calls: Vec<(&str, &str, Value)>) -> Response {
        Response {
            model: model.into(),
            content: calls
                .into_iter()
                .map(|(id, name, input)| {
                    json!({"type": "tool_use", "id": id, "name": name, "input": input})
                })
                .collect(),
            stop_reason: "tool_use".into(),
            usage: Usage {
                input_tokens: 1000,
                output_tokens: 100,
                ..Usage::default()
            },
        }
    }
}

/// Anything that can complete a [`Request`]: the Anthropic API, a mock, or a
/// future local model. Calls are blocking; run them on a worker thread.
pub trait Provider: Send + Sync {
    fn complete(&self, req: &Request) -> Result<Response, AiError>;
}

impl<P: Provider + ?Sized> Provider for &P {
    fn complete(&self, req: &Request) -> Result<Response, AiError> {
        (**self).complete(req)
    }
}

impl<P: Provider + ?Sized> Provider for Box<P> {
    fn complete(&self, req: &Request) -> Result<Response, AiError> {
        (**self).complete(req)
    }
}

/// Scripted provider for tests: returns queued responses in order and records
/// every request it was given.
#[derive(Default)]
pub struct MockProvider {
    script: Mutex<VecDeque<Result<Response, AiError>>>,
    seen: Mutex<Vec<Request>>,
}

impl MockProvider {
    pub fn new(script: Vec<Result<Response, AiError>>) -> MockProvider {
        MockProvider {
            script: Mutex::new(script.into()),
            seen: Mutex::new(Vec::new()),
        }
    }

    pub fn push(&self, r: Result<Response, AiError>) {
        self.script.lock().unwrap().push_back(r);
    }

    /// Requests received so far.
    pub fn requests(&self) -> Vec<Request> {
        self.seen.lock().unwrap().clone()
    }

    pub fn calls(&self) -> usize {
        self.seen.lock().unwrap().len()
    }

    pub fn remaining(&self) -> usize {
        self.script.lock().unwrap().len()
    }
}

impl Provider for MockProvider {
    fn complete(&self, req: &Request) -> Result<Response, AiError> {
        self.seen.lock().unwrap().push(req.clone());
        self.script
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| Err(AiError::InvalidResponse("mock script exhausted".into())))
    }
}

/// Running spend for the current calendar month (UTC). Persist it between runs
/// with [`Spend::load`] / [`Spend::save`].
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Spend {
    /// "YYYY-MM" the totals belong to.
    pub month: String,
    pub usd: f64,
    pub calls: u64,
    pub usage: Usage,
}

impl Spend {
    /// Reset the totals if the month changed.
    pub fn roll(&mut self, month: &str) {
        if self.month != month {
            *self = Spend {
                month: month.to_string(),
                ..Spend::default()
            };
        }
    }

    pub fn record(&mut self, usage: &Usage, usd: f64) {
        self.usd += usd;
        self.calls += 1;
        self.usage.add(usage);
    }

    /// Load from a JSON file; a missing or unreadable file gives an empty spend.
    pub fn load(path: &Path) -> Spend {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), AiError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| AiError::Io(e.to_string()))?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self).unwrap())
            .and_then(|_| std::fs::rename(&tmp, path))
            .map_err(|e| AiError::Io(format!("could not save AI spend: {e}")))
    }
}

/// Current month as "YYYY-MM" (UTC).
pub fn current_month() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    month_of_days((secs / 86_400) as i64)
}

/// Civil-from-days (Howard Hinnant) → "YYYY-MM".
fn month_of_days(z: i64) -> String {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}")
}

/// Wraps a provider with cost accounting and the monthly cap: refuses a call
/// when the estimated cost would take the month's spend over the cap.
pub struct Metered<P> {
    inner: P,
    spend: Mutex<Spend>,
    cap_usd: Option<f64>,
    month: fn() -> String,
}

impl<P: Provider> Metered<P> {
    pub fn new(inner: P, spend: Spend, cap_usd: Option<f64>) -> Metered<P> {
        Metered {
            inner,
            spend: Mutex::new(spend),
            cap_usd,
            month: current_month,
        }
    }

    /// Override the clock (tests).
    pub fn with_month(mut self, month: fn() -> String) -> Metered<P> {
        self.month = month;
        self
    }

    /// Snapshot of the spend, for display and persistence.
    pub fn spend(&self) -> Spend {
        self.spend.lock().unwrap().clone()
    }

    pub fn set_cap(&mut self, cap_usd: Option<f64>) {
        self.cap_usd = cap_usd;
    }

    pub fn inner(&self) -> &P {
        &self.inner
    }
}

/// Expected cost of a request before sending: estimated input plus a quarter of
/// `max_tokens` of output (responses rarely use the full allowance).
pub fn estimate_request_usd(req: &Request) -> f64 {
    let input = req.estimated_input_tokens();
    let p = price(&req.model, input);
    (input as f64 * p.input + (req.max_tokens as f64 / 4.0) * p.output) / 1_000_000.0
}

impl<P: Provider> Provider for Metered<P> {
    fn complete(&self, req: &Request) -> Result<Response, AiError> {
        {
            let mut s = self.spend.lock().unwrap();
            s.roll(&(self.month)());
            if let Some(cap) = self.cap_usd {
                if s.usd + estimate_request_usd(req) > cap {
                    return Err(AiError::CapReached {
                        spent_usd: s.usd,
                        cap_usd: cap,
                    });
                }
            }
        }
        let r = self.inner.complete(req)?;
        self.spend.lock().unwrap().record(&r.usage, r.cost_usd());
        Ok(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_formatting() {
        assert_eq!(month_of_days(0), "1970-01");
        // 2026-11-30 is day 20_787.
        assert_eq!(month_of_days(20_787), "2026-11");
        assert_eq!(month_of_days(20_788), "2026-12");
    }

    #[test]
    fn cost_of_usage() {
        let u = Usage {
            input_tokens: 1_000_000,
            output_tokens: 1_000_000,
            ..Usage::default()
        };
        assert!((u.cost_usd("claude-opus-5-5") - 24.0).abs() < 1e-9);
        // Haiku 5.5 prompts over 100K tokens use the long-context price.
        assert!((u.cost_usd("claude-haiku-5-5") - 3.0).abs() < 1e-9);
        let small = Usage {
            input_tokens: 50_000,
            output_tokens: 50_000,
            ..Usage::default()
        };
        assert!((small.cost_usd("claude-haiku-5-5") - 0.03).abs() < 1e-9);
    }

    #[test]
    fn spend_rolls_over_each_month() {
        let mut s = Spend {
            month: "2026-10".into(),
            usd: 5.0,
            calls: 3,
            ..Spend::default()
        };
        s.roll("2026-11");
        assert_eq!(s.usd, 0.0);
        assert_eq!(s.month, "2026-11");
    }
}
