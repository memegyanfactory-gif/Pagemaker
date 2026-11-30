//! Settings (AI-05), model IDs and prices — the one place to change them.

use serde::{Deserialize, Serialize};

/// Cheap, fast tier used for bulk semantic tagging.
pub const FAST_MODEL: &str = "claude-haiku-5-5";
/// Strongest tier, used for hard pages, the assistant and layout suggestions.
pub const STRONG_MODEL: &str = "claude-opus-5-5";
/// Default Messages API endpoint.
pub const DEFAULT_BASE_URL: &str = "https://api.anthropic.com";
/// `anthropic-version` header value.
pub const API_VERSION: &str = "2026-10-21";
/// Beta header that enables server-side refusal fallbacks (`fallbacks: "default"`).
pub const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

/// USD per million tokens.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ModelPrice {
    pub input: f64,
    pub output: f64,
    /// Cache reads.
    pub cache_read: f64,
    /// 5-minute cache writes (1.25 × input).
    pub cache_write: f64,
}

impl ModelPrice {
    const fn new(input: f64, output: f64, cache_read: f64) -> ModelPrice {
        ModelPrice {
            input,
            output,
            cache_read,
            cache_write: input * 1.25,
        }
    }
}

/// First-party API prices (cached 2026-11-03 in the Claude API reference).
/// Unknown models are priced as Opus 5 so cost estimates err on the high side.
pub fn price(model: &str, prompt_tokens: u64) -> ModelPrice {
    let m = model.trim_start_matches("anthropic.");
    match m {
        // Haiku 5.5: $0.10 / $0.50 up to 100K prompt tokens, $0.50 / $2.50 beyond.
        "claude-haiku-5-5" if prompt_tokens > 100_000 => ModelPrice::new(0.50, 2.50, 0.05),
        "claude-haiku-5-5" => ModelPrice::new(0.10, 0.50, 0.01),
        "claude-haiku-4-5" => ModelPrice::new(1.0, 5.0, 0.10),
        "claude-sonnet-5-5" => ModelPrice::new(2.0, 10.0, 0.10),
        "claude-sonnet-5" => ModelPrice::new(2.0, 10.0, 0.20),
        "claude-sonnet-4-6" => ModelPrice::new(3.0, 15.0, 0.30),
        "claude-opus-5-5" => ModelPrice::new(4.0, 20.0, 0.20),
        "claude-opus-5" | "claude-opus-4-8" | "claude-opus-4-7" | "claude-opus-4-6" => {
            ModelPrice::new(5.0, 25.0, 0.50)
        }
        "claude-fable-5-2" => ModelPrice::new(8.0, 40.0, 0.20),
        "claude-fable-5-1" | "claude-fable-5" => ModelPrice::new(10.0, 50.0, 0.25),
        _ => ModelPrice::new(5.0, 25.0, 0.50),
    }
}

/// Models that accept the server-side refusal fallback (`fallbacks: "default"`).
pub fn supports_server_fallback(model: &str) -> bool {
    matches!(
        model,
        "claude-opus-5-5" | "claude-opus-5" | "claude-sonnet-5-5" | "claude-fable-5-1"
    ) || model.starts_with("claude-fable-5-2")
}

/// An API key. `Debug` and `Display` never print it.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

impl ApiKey {
    pub fn new(key: impl Into<String>) -> ApiKey {
        ApiKey(key.into().trim().to_string())
    }

    /// The secret itself — only for the HTTP header and the credential store.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `sk-ant-…abcd` for the settings panel.
    pub fn masked(&self) -> String {
        let tail: String = self
            .0
            .chars()
            .rev()
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        format!("sk-ant-…{tail}")
    }
}

impl std::fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ApiKey(<redacted>)")
    }
}

/// AI settings (AI-05). Serialisable for the app's settings file; the key is
/// never serialised — it lives in the OS credential store ([`crate::keys`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AiConfig {
    #[serde(skip)]
    pub api_key: Option<ApiKey>,
    pub fast_model: String,
    pub strong_model: String,
    pub base_url: String,
    /// Monthly spend cap in USD; `None` = no cap.
    pub monthly_cap_usd: Option<f64>,
    /// Show the privacy summary and ask before anything is sent.
    pub ask_before_sending: bool,
    /// Whole-request timeout in seconds.
    pub timeout_secs: u64,
    /// Retries on 429 / 5xx / overloaded / network errors.
    pub max_retries: u32,
    /// Tool-use loop cap for the assistant.
    pub assistant_max_iterations: u32,
    /// `output_config.effort` for the assistant (Opus 5.5 defaults to "medium").
    pub assistant_effort: String,
    /// `output_config.effort` for semantic tagging.
    pub tagging_effort: String,
    /// Send `fallbacks: "default"` on models that support it, so a safety
    /// refusal is retried server-side on a fallback model.
    pub refusal_fallback: bool,
    /// Send page thumbnails with the semantic pass (not implemented yet; the
    /// privacy summary reports it).
    pub send_images: bool,
}

impl Default for AiConfig {
    fn default() -> Self {
        AiConfig {
            api_key: None,
            fast_model: FAST_MODEL.into(),
            strong_model: STRONG_MODEL.into(),
            base_url: DEFAULT_BASE_URL.into(),
            monthly_cap_usd: Some(10.0),
            ask_before_sending: true,
            timeout_secs: 300,
            max_retries: 3,
            assistant_max_iterations: 12,
            assistant_effort: "medium".into(),
            tagging_effort: "low".into(),
            refusal_fallback: true,
            send_images: false,
        }
    }
}

impl AiConfig {
    /// Fill `api_key` from the credential store or `ANTHROPIC_API_KEY`.
    pub fn with_stored_key(mut self) -> AiConfig {
        if self.api_key.is_none() {
            self.api_key = crate::keys::load_api_key();
        }
        self
    }

    /// Is a key available (AI features enabled)?
    pub fn is_configured(&self) -> bool {
        self.api_key.as_ref().is_some_and(|k| !k.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_is_never_printed() {
        let c = AiConfig {
            api_key: Some(ApiKey::new("sk-ant-secret-1234")),
            ..AiConfig::default()
        };
        let dbg = format!("{c:?}");
        assert!(!dbg.contains("secret"));
        let json = serde_json::to_string(&c).unwrap();
        assert!(!json.contains("secret"));
        assert_eq!(c.api_key.unwrap().masked(), "sk-ant-…1234");
    }

    #[test]
    fn prices() {
        assert_eq!(price(FAST_MODEL, 1000).input, 0.10);
        assert_eq!(price(FAST_MODEL, 200_000).input, 0.50);
        assert_eq!(price(STRONG_MODEL, 0).output, 20.0);
        assert!(supports_server_fallback(STRONG_MODEL));
        assert!(!supports_server_fallback(FAST_MODEL));
    }
}
