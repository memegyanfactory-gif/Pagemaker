//! AI layer: the LLM semantic pass for imports, the document assistant and
//! layout suggestions (docs/TODO.md IMP-21…27, AI-01…05; research §4.5).
//!
//! Everything here is blocking; the app runs it on a worker thread. Network
//! access goes through a [`Provider`]: [`AnthropicProvider`] for the Claude API,
//! [`MockProvider`] for tests, wrapped in [`Metered`] for cost accounting and the
//! monthly cap.
//!
//! ```no_run
//! # use pm_ai::*;
//! let cfg = AiConfig::default().with_stored_key();
//! let provider = Metered::new(AnthropicProvider::new(&cfg)?, Spend::default(), cfg.monthly_cap_usd);
//! # Ok::<(), AiError>(())
//! ```

pub mod anthropic;
pub mod assistant;
pub mod config;
pub mod editorial;
pub mod error;
pub mod keys;
pub mod layout;
pub mod manuscript;
pub mod provider;
pub mod semantic;
pub mod templates;

pub use anthropic::AnthropicProvider;
pub use assistant::{
    fix_heading_level, fix_overset, relabel_selection, tidy_widows, Assistant, AssistantTurn,
    Conversation, LayoutFacts, LineIssue, ToolCallLog,
};
pub use config::{AiConfig, ApiKey, FAST_MODEL, STRONG_MODEL};
pub use error::AiError;
pub use layout::{suggest_layout, suggest_layout_rules, LayoutSuggestion};
pub use provider::{
    current_month, Message, Metered, MockProvider, Provider, Request, Response, Spend, Usage,
};
pub use semantic::{
    describe, estimate, privacy_summary, rules_only, run_semantic_pass, ChangeSummary, Estimate,
    PageBatch, PrivacySummary, Progress, SemanticOptions, SemanticResult,
};

/// Build the metered Claude provider from settings and a persisted spend.
pub fn connect(cfg: &AiConfig, spend: Spend) -> Result<Metered<AnthropicProvider>, AiError> {
    Ok(Metered::new(
        AnthropicProvider::new(cfg)?,
        spend,
        cfg.monthly_cap_usd,
    ))
}
