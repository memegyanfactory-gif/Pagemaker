//! Claude Messages API over blocking HTTP (ureq + rustls).
//!
//! Raw HTTP is used because there is no official Rust SDK. The request shape
//! follows the Claude API reference: `POST /v1/messages`, `x-api-key`,
//! `anthropic-version`, structured output via `output_config.format`, effort via
//! `output_config.effort`, prompt caching via `cache_control`, and server-side
//! refusal fallbacks via `fallbacks: "default"` + beta header.

use std::time::Duration;

use serde_json::{json, Value};

use crate::config::{supports_server_fallback, AiConfig, ApiKey, API_VERSION, FALLBACK_BETA};
use crate::error::AiError;
use crate::provider::{Provider, Request, Response, Speaker, Usage};

pub struct AnthropicProvider {
    agent: ureq::Agent,
    key: ApiKey,
    base_url: String,
    max_retries: u32,
}

impl std::fmt::Debug for AnthropicProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnthropicProvider")
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

impl AnthropicProvider {
    /// Build from settings. Fails with [`AiError::NotConfigured`] without a key.
    pub fn new(cfg: &AiConfig) -> Result<AnthropicProvider, AiError> {
        let key = cfg
            .api_key
            .clone()
            .filter(|k| !k.is_empty())
            .ok_or(AiError::NotConfigured)?;
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_global(Some(Duration::from_secs(cfg.timeout_secs.max(10))))
            .user_agent("pagemaker-pm-ai/0.0")
            .build()
            .into();
        Ok(AnthropicProvider {
            agent,
            key,
            base_url: cfg.base_url.trim_end_matches('/').to_string(),
            max_retries: cfg.max_retries,
        })
    }

    fn send_once(&self, req: &Request) -> Result<Response, (AiError, Option<Duration>)> {
        let body = build_body(req).to_string();
        let mut r = self
            .agent
            .post(format!("{}/v1/messages", self.base_url))
            .header("x-api-key", self.key.expose())
            .header("anthropic-version", API_VERSION)
            .header("content-type", "application/json");
        if uses_fallback(req) {
            r = r.header("anthropic-beta", FALLBACK_BETA);
        }
        let mut resp = r
            .send(body.as_str())
            .map_err(|e| (map_transport(e), None))?;
        let status = resp.status().as_u16();
        let retry_after = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<f64>().ok())
            .map(|s| Duration::from_secs_f64(s.clamp(0.0, 60.0)));
        let text = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| (map_transport(e), None))?;
        parse_response(status, &text).map_err(|e| (e, retry_after))
    }
}

fn uses_fallback(req: &Request) -> bool {
    req.refusal_fallback && supports_server_fallback(&req.model)
}

impl Provider for AnthropicProvider {
    fn complete(&self, req: &Request) -> Result<Response, AiError> {
        let mut attempt = 0;
        loop {
            match self.send_once(req) {
                Ok(r) => return Ok(r),
                Err((e, retry_after)) => {
                    if !e.is_retryable() || attempt >= self.max_retries {
                        return Err(e);
                    }
                    let backoff = Duration::from_millis(1000 << attempt.min(5));
                    std::thread::sleep(retry_after.unwrap_or(backoff).max(backoff / 2));
                    attempt += 1;
                }
            }
        }
    }
}

fn map_transport(e: ureq::Error) -> AiError {
    match e {
        ureq::Error::Timeout(_) => AiError::Timeout,
        ureq::Error::HostNotFound => AiError::Network("host not found".into()),
        ureq::Error::Io(io) => AiError::Network(io.to_string()),
        ureq::Error::Tls(m) => AiError::Network(format!("TLS: {m}")),
        other => AiError::Network(other.to_string()),
    }
}

/// The JSON body for `POST /v1/messages`.
pub fn build_body(req: &Request) -> Value {
    let mut system = json!({"type": "text", "text": req.system});
    if req.cache_system {
        system["cache_control"] = json!({"type": "ephemeral"});
    }
    let messages: Vec<Value> = req
        .messages
        .iter()
        .map(|m| {
            json!({
                "role": match m.role { Speaker::User => "user", Speaker::Assistant => "assistant" },
                "content": m.content,
            })
        })
        .collect();
    let mut body = json!({
        "model": req.model,
        "max_tokens": req.max_tokens,
        "messages": messages,
    });
    if !req.system.is_empty() {
        body["system"] = json!([system]);
    }
    if !req.tools.is_empty() || !req.server_tools.is_empty() {
        let mut tools: Vec<Value> = req
            .tools
            .iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": t.description,
                    "input_schema": t.input_schema,
                })
            })
            .collect();
        tools.extend(req.server_tools.iter().cloned());
        body["tools"] = Value::Array(tools);
    }
    let mut output = serde_json::Map::new();
    if let Some(schema) = &req.json_schema {
        output.insert(
            "format".into(),
            json!({"type": "json_schema", "schema": schema}),
        );
    }
    if let Some(effort) = &req.effort {
        output.insert("effort".into(), json!(effort));
    }
    if !output.is_empty() {
        body["output_config"] = Value::Object(output);
    }
    if req.cache_conversation {
        body["cache_control"] = json!({"type": "ephemeral"});
    }
    if uses_fallback(req) {
        body["fallbacks"] = json!("default");
    }
    body
}

/// Map an HTTP status + body to a [`Response`] or a user-facing error.
pub fn parse_response(status: u16, text: &str) -> Result<Response, AiError> {
    let v: Value = serde_json::from_str(text).map_err(|_| {
        if status >= 500 {
            AiError::Api {
                status,
                kind: "server_error".into(),
                message: "the service returned an unreadable error".into(),
            }
        } else {
            AiError::InvalidResponse(format!("HTTP {status}: body is not JSON"))
        }
    })?;
    if !(200..300).contains(&status) || v["type"] == "error" {
        let kind = v["error"]["type"].as_str().unwrap_or("error").to_string();
        let message = v["error"]["message"]
            .as_str()
            .unwrap_or("no details")
            .to_string();
        let code = v["error"]["details"]["error_code"].as_str().unwrap_or("");
        return Err(match (status, kind.as_str()) {
            (401, _) | (_, "authentication_error") => AiError::BadKey(message),
            (403, _) | (_, "permission_error") => AiError::BadKey(message),
            (402, _) | (_, "billing_error") => AiError::Billing(message),
            (429, _) if code == "enforced_spend_limit_reached" => AiError::Billing(message),
            (429, _) | (_, "rate_limit_error") => AiError::RateLimited(message),
            (529, _) | (_, "overloaded_error") => AiError::Overloaded,
            _ => AiError::Api {
                status,
                kind,
                message,
            },
        });
    }
    let usage: Usage = serde_json::from_value(v["usage"].clone()).unwrap_or_default();
    let stop_reason = v["stop_reason"].as_str().unwrap_or("").to_string();
    if stop_reason == "refusal" {
        let cat = v["stop_details"]["category"]
            .as_str()
            .map(|c| format!(" (category: {c})"))
            .unwrap_or_default();
        return Err(AiError::Refused(cat));
    }
    Ok(Response {
        model: v["model"].as_str().unwrap_or("").to_string(),
        content: v["content"].as_array().cloned().unwrap_or_default(),
        stop_reason,
        usage,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::{Message, ToolDef};

    #[test]
    fn body_shape() {
        let req = Request {
            model: "claude-opus-5-5".into(),
            system: "sys".into(),
            messages: vec![Message::user_text("hi")],
            tools: vec![ToolDef {
                name: "t".into(),
                description: "d".into(),
                input_schema: json!({"type": "object"}),
            }],
            max_tokens: 100,
            json_schema: None,
            effort: Some("medium".into()),
            cache_system: true,
            cache_conversation: true,
            refusal_fallback: true,
            server_tools: Vec::new(),
        };
        let b = build_body(&req);
        assert_eq!(b["system"][0]["cache_control"]["type"], "ephemeral");
        assert_eq!(b["cache_control"]["type"], "ephemeral");
        assert_eq!(b["output_config"]["effort"], "medium");
        assert_eq!(b["fallbacks"], "default");
        assert_eq!(b["messages"][0]["role"], "user");
        assert!(b.get("thinking").is_none());
        assert!(b.get("temperature").is_none());

        let haiku = Request {
            model: "claude-haiku-5-5".into(),
            json_schema: Some(json!({"type": "object"})),
            ..req
        };
        let b = build_body(&haiku);
        assert!(b.get("fallbacks").is_none());
        assert_eq!(b["output_config"]["format"]["type"], "json_schema");
    }

    #[test]
    fn errors_are_mapped() {
        let e = parse_response(
            401,
            r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#,
        )
        .unwrap_err();
        assert!(matches!(e, AiError::BadKey(_)));
        assert!(e.to_string().contains("Settings"));
        let e = parse_response(
            529,
            r#"{"type":"error","error":{"type":"overloaded_error","message":"x"}}"#,
        )
        .unwrap_err();
        assert!(e.is_retryable());
        let e = parse_response(
            429,
            r#"{"type":"error","error":{"type":"rate_limit_error","message":"cap","details":{"error_code":"enforced_spend_limit_reached"}}}"#,
        )
        .unwrap_err();
        assert!(matches!(e, AiError::Billing(_)));
        assert!(!e.is_retryable());
    }

    #[test]
    fn success_parses_usage_and_blocks() {
        let r = parse_response(
            200,
            r#"{"type":"message","model":"claude-opus-5-5","stop_reason":"end_turn",
                "content":[{"type":"thinking","thinking":"","signature":"s"},{"type":"text","text":"ok"}],
                "usage":{"input_tokens":10,"output_tokens":5,"cache_read_input_tokens":100}}"#,
        )
        .unwrap();
        assert_eq!(r.text(), "ok");
        assert_eq!(r.content.len(), 2);
        assert_eq!(r.usage.cache_read_input_tokens, 100);
        let e = parse_response(
            200,
            r#"{"type":"message","model":"m","stop_reason":"refusal","stop_details":{"category":"cyber"},"content":[],"usage":{}}"#,
        )
        .unwrap_err();
        assert!(matches!(e, AiError::Refused(_)));
    }
}
