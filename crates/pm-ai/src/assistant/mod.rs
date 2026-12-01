//! Document assistant (AI-01 … AI-03): a tool-use loop on the strong model.
//! Read tools run directly; edit tools are collected into one proposed
//! `Command::Batch` that the app shows for review and applies as one undo step.

mod fix;
mod tools;

use pm_model::doc::Document;
use pm_model::edit::Command;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub use fix::{fix_heading_level, fix_overset, relabel_selection, tidy_widows};
pub use tools::{tool_defs, LayoutFacts, LineIssue, Session, READ_TOOLS};

use crate::config::AiConfig;
use crate::error::AiError;
use crate::provider::{Message, Provider, Request, Speaker, Usage};

const SYSTEM_PROMPT: &str = "\
You are the layout assistant inside a desktop-publishing app (like PageMaker). The user \
has a document made of stories; a story is an ordered list of blocks with stable integer \
ids. Each block has a role (heading 1-6, paragraph, list item, quote, caption, code, \
table, figure, page break) and the app lays the text out automatically into pages, \
columns and frames from the page setup and the style sheet. You change the document only \
through the tools.

How to work:
- Read before you edit: use get_outline, get_blocks, find_text, get_page_setup, \
get_styles and get_layout_stats to understand the document and its layout.
- Your edits are not applied immediately. They are collected and shown to the user as \
one reviewable change, which they accept or reject as a single undo step. Tools report \
the state including your proposed edits.
- Never invent, rewrite, shorten or delete document content unless the user asks you to \
write or remove text. Fixing layout means changing styles, page setup and roles, not \
words.
- Prefer styles over local formatting: change a role's style (set_style, set_body_size, \
apply_template) rather than formatting individual blocks.
- Make the smallest set of changes that does what the user asked. Typographic defaults: \
body 9-12 pt, leading about 1.2-1.4 × size, 55-75 characters per line.
- When you are done, reply briefly in plain sentences: what you changed and why, or what \
you found. Do not repeat document text at length. If something cannot be done with the \
tools, say so.";

/// A chat with the assistant. Serialisable so the app can keep it with the document.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Conversation {
    pub messages: Vec<Message>,
    /// Told to the model with the next user message (e.g. "changes rejected").
    #[serde(default)]
    pending_note: Option<String>,
}

impl Conversation {
    pub fn new() -> Conversation {
        Conversation::default()
    }

    /// Report whether the user applied the last proposed change.
    pub fn mark_applied(&mut self, applied: bool) {
        self.pending_note = Some(if applied {
            "(The user applied your proposed changes.)".into()
        } else {
            "(The user rejected your proposed changes; they were not applied.)".into()
        });
    }

    pub fn clear(&mut self) {
        self.messages.clear();
        self.pending_note = None;
    }

    /// User-visible transcript: (is_user, text) for each text block.
    pub fn transcript(&self) -> Vec<(bool, String)> {
        self.messages
            .iter()
            .flat_map(|m| {
                m.content
                    .iter()
                    .filter(|b| b["type"] == "text")
                    .filter_map(|b| b["text"].as_str())
                    .filter(|t| !t.starts_with("(The user "))
                    .map(move |t| (m.role == Speaker::User, t.to_string()))
            })
            .collect()
    }
}

/// One logged tool call.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ToolCallLog {
    pub name: String,
    pub input: Value,
    pub ok: bool,
    /// First ~200 characters of the result.
    pub result: String,
}

/// What a `send` produced.
#[derive(Debug, Clone, PartialEq)]
pub struct AssistantTurn {
    /// The assistant's reply text.
    pub reply: String,
    /// Proposed edits as one `Command::Batch`; `None` when nothing changes.
    pub proposed: Option<Command>,
    /// Human-readable change list for the review UI, in order.
    pub changes: Vec<String>,
    pub tool_calls: Vec<ToolCallLog>,
    pub usage: Usage,
    pub usd: f64,
    /// The loop hit the iteration cap or `max_tokens` before finishing.
    pub truncated: bool,
}

/// The assistant. Blocking; call on a worker thread.
pub struct Assistant;

impl Assistant {
    /// Send a user message and run the tool loop. On success `history` gains the
    /// user message, the model's turns and the tool results; on error it is left
    /// unchanged.
    pub fn send(
        provider: &dyn Provider,
        cfg: &AiConfig,
        doc: &Document,
        facts: &LayoutFacts,
        history: &mut Conversation,
        user_msg: &str,
    ) -> Result<AssistantTurn, AiError> {
        let mut msgs = history.messages.clone();
        let mut content = Vec::new();
        if let Some(n) = &history.pending_note {
            content.push(json!({"type": "text", "text": n}));
        }
        content.push(json!({"type": "text", "text": user_msg}));
        push_user(&mut msgs, content);

        let tools = tool_defs();
        let mut session = Session::new(doc, facts);
        let mut log = Vec::new();
        let mut usage = Usage::default();
        let mut usd = 0.0;
        let mut reply = String::new();
        let mut truncated = false;
        let max_iter = cfg.assistant_max_iterations.max(1);

        for iter in 0..max_iter {
            let req = Request {
                model: cfg.strong_model.clone(),
                system: SYSTEM_PROMPT.to_string(),
                messages: msgs.clone(),
                tools: tools.clone(),
                max_tokens: 16_000,
                json_schema: None,
                effort: Some(cfg.assistant_effort.clone()),
                cache_system: true,
                cache_conversation: true,
                refusal_fallback: cfg.refusal_fallback,
                server_tools: Vec::new(),
            };
            let resp = provider.complete(&req)?;
            usage.add(&resp.usage);
            usd += resp.cost_usd();
            msgs.push(Message {
                role: Speaker::Assistant,
                content: resp.content.clone(),
            });
            let text = resp.text();
            if !text.trim().is_empty() {
                if !reply.is_empty() {
                    reply.push_str("\n\n");
                }
                reply.push_str(text.trim());
            }
            let calls = resp.tool_uses();
            if calls.is_empty() {
                truncated = resp.stop_reason == "max_tokens";
                break;
            }
            let mut results = Vec::new();
            for c in calls {
                let out = session.run(&c.name, &c.input);
                let (ok, body) = match out {
                    Ok(s) => (true, s),
                    Err(e) => (false, format!("error: {e}")),
                };
                log.push(ToolCallLog {
                    name: c.name.clone(),
                    input: c.input.clone(),
                    ok,
                    result: body.chars().take(200).collect(),
                });
                let mut r = json!({"type": "tool_result", "tool_use_id": c.id, "content": body});
                if !ok {
                    r["is_error"] = json!(true);
                }
                results.push(r);
            }
            push_user(&mut msgs, results);
            if iter + 1 == max_iter {
                truncated = true;
                // The history ends with tool results; the next user message is
                // merged into that turn (see `push_user`).
                if reply.is_empty() {
                    reply = "I stopped before finishing (too many steps). The changes so far \
                             are listed for review."
                        .into();
                }
            }
        }

        history.messages = msgs;
        history.pending_note = None;
        let proposed = if session.cmds.is_empty() {
            None
        } else {
            Some(Command::Batch(session.cmds))
        };
        Ok(AssistantTurn {
            reply,
            proposed,
            changes: session.changes,
            tool_calls: log,
            usage,
            usd,
            truncated,
        })
    }
}

/// Append user content, merging into a trailing user turn (tool results).
fn push_user(msgs: &mut Vec<Message>, content: Vec<Value>) {
    match msgs.last_mut() {
        Some(m) if m.role == Speaker::User => m.content.extend(content),
        _ => msgs.push(Message {
            role: Speaker::User,
            content,
        }),
    }
}
