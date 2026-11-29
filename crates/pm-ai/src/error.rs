//! Errors with messages fit to show the user as-is.

#[derive(Debug, Clone, PartialEq)]
pub enum AiError {
    /// No API key configured.
    NotConfigured,
    /// The key was rejected (401) or lacks permission (403).
    BadKey(String),
    /// Could not reach the API (DNS, connection, TLS).
    Network(String),
    /// The request timed out.
    Timeout,
    /// Still rate-limited / overloaded after retries.
    RateLimited(String),
    Overloaded,
    /// The local monthly cap would be exceeded.
    CapReached {
        spent_usd: f64,
        cap_usd: f64,
    },
    /// The account's spend limit or credit balance at Anthropic is exhausted.
    Billing(String),
    /// Any other API error.
    Api {
        status: u16,
        kind: String,
        message: String,
    },
    /// The model declined the request (`stop_reason: "refusal"`).
    Refused(String),
    /// The response could not be understood or failed validation.
    InvalidResponse(String),
    /// The user cancelled.
    Cancelled,
    /// Local I/O (cache, spend file, credential store).
    Io(String),
}

impl AiError {
    /// Worth retrying with backoff?
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            AiError::Network(_) | AiError::Timeout | AiError::RateLimited(_) | AiError::Overloaded
        ) || matches!(self, AiError::Api { status, .. } if *status >= 500)
    }
}

impl std::fmt::Display for AiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AiError::NotConfigured => {
                f.write_str("AI is not set up: add an Anthropic API key in Settings › AI.")
            }
            AiError::BadKey(m) => write!(
                f,
                "The API key was rejected ({m}). Check the key in Settings › AI."
            ),
            AiError::Network(m) => write!(
                f,
                "Could not reach the AI service ({m}). Check your internet connection."
            ),
            AiError::Timeout => f.write_str("The AI service took too long to answer. Try again."),
            AiError::RateLimited(m) => {
                write!(
                    f,
                    "The AI service is rate-limiting requests ({m}). Try again shortly."
                )
            }
            AiError::Overloaded => {
                f.write_str("The AI service is overloaded right now. Try again in a minute.")
            }
            AiError::CapReached { spent_usd, cap_usd } => write!(
                f,
                "Monthly AI spending cap reached (${spent_usd:.2} of ${cap_usd:.2}). \
                 Raise the cap in Settings › AI to continue."
            ),
            AiError::Billing(m) => write!(f, "Your Anthropic account cannot be billed: {m}"),
            AiError::Api {
                status,
                kind,
                message,
            } => write!(f, "AI service error {status} ({kind}): {message}"),
            AiError::Refused(m) => write!(f, "The model declined this request{m}."),
            AiError::InvalidResponse(m) => write!(f, "Unexpected AI response: {m}"),
            AiError::Cancelled => f.write_str("Cancelled."),
            AiError::Io(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for AiError {}
