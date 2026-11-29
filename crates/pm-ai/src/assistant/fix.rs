//! AI-03 "Fix this" actions: canned instructions on top of the assistant.

use pm_model::doc::{BlockId, Document};

use super::{Assistant, AssistantTurn, Conversation, LayoutFacts};
use crate::config::AiConfig;
use crate::error::AiError;
use crate::provider::Provider;

/// Resolve overset text without touching content.
pub fn fix_overset(
    provider: &dyn Provider,
    cfg: &AiConfig,
    doc: &Document,
    facts: &LayoutFacts,
    history: &mut Conversation,
) -> Result<AssistantTurn, AiError> {
    Assistant::send(
        provider,
        cfg,
        doc,
        facts,
        history,
        "Fix this: the text is overset (it does not fit in the available pages). Check \
         get_layout_stats and get_styles, then make it fit with the least visible changes: \
         slightly smaller body size or leading, less space before/after headings, or a \
         little tighter margins — in that order of preference. Do not delete or rewrite any \
         text. Explain the changes in one or two sentences.",
    )
}

/// Tidy widows, orphans and stranded headings.
pub fn tidy_widows(
    provider: &dyn Provider,
    cfg: &AiConfig,
    doc: &Document,
    facts: &LayoutFacts,
    history: &mut Conversation,
) -> Result<AssistantTurn, AiError> {
    Assistant::send(
        provider,
        cfg,
        doc,
        facts,
        history,
        "Fix this: tidy the widows, orphans and stranded headings reported by \
         get_layout_stats. Use style settings (widows/orphans, keep_with_next, spacing) \
         rather than editing text or forcing breaks. Do not change any text.",
    )
}

/// Check and correct the level of one heading against its neighbours.
pub fn fix_heading_level(
    provider: &dyn Provider,
    cfg: &AiConfig,
    doc: &Document,
    facts: &LayoutFacts,
    history: &mut Conversation,
    block: BlockId,
) -> Result<AssistantTurn, AiError> {
    Assistant::send(
        provider,
        cfg,
        doc,
        facts,
        history,
        &format!(
            "Fix this: check the heading level of block {} against the document outline \
             (get_outline) and the headings around it. If the level is wrong, correct it \
             with set_role. Do not change any text.",
            block.0
        ),
    )
}

/// Re-run role detection on a selection of blocks.
pub fn relabel_selection(
    provider: &dyn Provider,
    cfg: &AiConfig,
    doc: &Document,
    facts: &LayoutFacts,
    history: &mut Conversation,
    ids: &[BlockId],
) -> Result<AssistantTurn, AiError> {
    let list: Vec<String> = ids.iter().map(|b| b.0.to_string()).collect();
    Assistant::send(
        provider,
        cfg,
        doc,
        facts,
        history,
        &format!(
            "Fix this: re-check the roles of blocks [{}] (read them with get_blocks, and \
             their neighbours if needed). Correct any wrong role (heading level, list item, \
             quote, caption, code, paragraph) with set_role. Do not change any text.",
            list.join(", ")
        ),
    )
}
