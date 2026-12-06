//! Provider protocol families (M5+). Anthropic + OpenAI request shapes and live HTTPS.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::time::Instant;

#[derive(Debug, Clone)]
pub struct ProviderConfig {
    pub family: String,
    pub endpoint: String,
    pub model: String,
    pub secret_name: String,
}

#[derive(Debug, Clone)]
pub struct ChatResult {
    pub text: String,
    pub latency_ms: u128,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub raw: Value,
    pub streamed: bool,
}

pub fn builtins() -> Vec<Value> {
    vec![
        json!({
            "id": "anthropic",
            "family": "anthropic",
            "label": "Anthropic",
            "default_endpoint": "https://api.anthropic.com",
            "default_model": "claude-sonnet-4-20250514",
            "auth": "x-api-key",
            "secret_name": "provider-anthropic",
        }),
        json!({
            "id": "openai",
            "family": "openai",
            "label": "OpenAI",
            "default_endpoint": "https://api.openai.com/v1",
            "default_model": "gpt-4.1",
            "auth": "bearer",
            "secret_name": "provider-openai",
        }),
        json!({
            "id": "qwencloud",
            "family": "openai",
            "label": "Qwen",
            "default_endpoint": "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1",
            "default_model": "qwen-plus",
            "auth": "bearer",
            "secret_name": "provider-qwencloud",
        }),
        json!({
            "id": "qwencloud-anthropic",
            "family": "anthropic",
            "label": "Qwen Anthropic",
            "default_endpoint": "https://token-plan.maas.qwencloudapi.com/apps/anthropic",
            "default_model": "qwen-plus",
            "auth": "x-api-key",
            "secret_name": "provider-qwencloud",
        }),
        json!({
            "id": "openrouter",
            "family": "openai",
            "label": "OpenRouter",
            "default_endpoint": "https://openrouter.ai/api/v1",
            "default_model": "qwen/qwen-2.5-coder-32b-instruct",
            "auth": "bearer",
            "secret_name": "provider-openrouter",
        }),
        json!({
            "id": "ollama",
            "family": "openai",
            "label": "Ollama",
            "default_endpoint": "http://127.0.0.1:11434/v1",
            "default_model": "qwen2.5-coder",
            "auth": "none",
            "secret_name": "provider-ollama",
        }),
    ]
}

/// Build a wire-ready chat request body without performing I/O.
pub fn build_chat_request(family: &str, model: &str, user_text: &str) -> Result<Value, String> {
    match family {
        "anthropic" => Ok(json!({
            "model": model,
            "max_tokens": 1024,
            "messages": [{ "role": "user", "content": user_text }],
        })),
        "openai" => Ok(json!({
            "model": model,
            "messages": [
                { "role": "system", "content": "You are GADE's coding agent." },
                { "role": "user", "content": user_text }
            ],
        })),
        other => Err(format!("unknown provider family: {other}")),
    }
}

pub fn validate_custom(endpoint: &str, family: &str) -> Result<(), String> {
    if !matches!(family, "anthropic" | "openai") {
        return Err("family must be anthropic|openai".into());
    }
    if !(endpoint.starts_with("https://")
        || endpoint.starts_with("http://127.0.0.1")
        || endpoint.starts_with("http://localhost"))
    {
        return Err("endpoint must be https:// or local http".into());
    }
    Ok(())
}

/// Live chat call. The API key is passed by value from the keystore and must not be logged.
/// Fault text stored as a key is refused before any HTTP request.
pub fn chat(
    family: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    user_text: &str,
) -> Result<ChatResult, String> {
    chat_streaming(family, endpoint, model, api_key, user_text, |_| {})
}

/// Streaming chat. `on_delta` receives text fragments as they arrive.
pub fn chat_streaming(
    family: &str,
    endpoint: &str,
    model: &str,
    api_key: &str,
    user_text: &str,
    mut on_delta: impl FnMut(&str),
) -> Result<ChatResult, String> {
    if gade_platform::secrets::looks_like_error_secret(api_key) {
        return Err(gade_platform::secrets::BAD_API_KEY_MESSAGE.into());
    }
    match family {
        "openai" => chat_openai_stream(endpoint, model, api_key, user_text, &mut on_delta),
        "anthropic" => chat_anthropic_stream(endpoint, model, api_key, user_text, &mut on_delta),
        other => Err(format!("unknown provider family: {other}")),
    }
}

fn chat_openai_stream(
    endpoint: &str,
    model: &str,
    api_key: &str,
    user_text: &str,
    on_delta: &mut dyn FnMut(&str),
) -> Result<ChatResult, String> {
    let mut body = build_chat_request("openai", model, user_text)?;
    if let Some(obj) = body.as_object_mut() {
        obj.insert("stream".into(), Value::Bool(true));
    }
    let start = Instant::now();
    let base = endpoint.trim_end_matches('/');
    let url = if base.ends_with("/chat/completions") {
        base.to_string()
    } else {
        format!("{base}/chat/completions")
    };
    let mut req = ureq::post(&url)
        .set("content-type", "application/json")
        .set("accept", "text/event-stream");
    if !api_key.is_empty() {
        req = req.set("authorization", &format!("Bearer {api_key}"));
    }
    let resp = req
        .send_json(body)
        .map_err(|e| format!("provider HTTP error: {e}"))?;
    let mut reader = resp.into_reader();
    let buffered = BufReader::new(&mut reader);
    let mut text = String::new();
    for line in buffered.lines() {
        let line = line.map_err(|e| format!("stream read: {e}"))?;
        let Some(data) = line.strip_prefix("data: ") else {
            continue;
        };
        if data.trim() == "[DONE]" {
            break;
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        if let Some(delta) = v
            .pointer("/choices/0/delta/content")
            .and_then(|c| c.as_str())
        {
            if !delta.is_empty() {
                text.push_str(delta);
                on_delta(delta);
            }
        }
    }
    if text.is_empty() {
        return Err("openai stream produced no content".into());
    }
    Ok(ChatResult {
        text,
        latency_ms: start.elapsed().as_millis(),
        input_tokens: None,
        output_tokens: None,
        raw: json!({ "streamed": true, "family": "openai" }),
        streamed: true,
    })
}

fn chat_anthropic_stream(
    endpoint: &str,
    model: &str,
    api_key: &str,
    user_text: &str,
    on_delta: &mut dyn FnMut(&str),
) -> Result<ChatResult, String> {
    let mut body = build_chat_request("anthropic", model, user_text)?;
    if let Some(obj) = body.as_object_mut() {
        obj.insert("stream".into(), Value::Bool(true));
    }
    let start = Instant::now();
    let base = endpoint.trim_end_matches('/');
    let url = if base.ends_with("/v1/messages") {
        base.to_string()
    } else {
        format!("{base}/v1/messages")
    };
    let resp = ureq::post(&url)
        .set("content-type", "application/json")
        .set("x-api-key", api_key)
        .set("anthropic-version", "2023-06-01")
        .set("accept", "text/event-stream")
        .send_json(body)
        .map_err(|e| format!("provider HTTP error: {e}"))?;
    let mut reader = resp.into_reader();
    let buffered = BufReader::new(&mut reader);
    let mut text = String::new();
    let mut input_tokens = None;
    let mut output_tokens = None;
    for line in buffered.lines() {
        let line = line.map_err(|e| format!("stream read: {e}"))?;
        let Some(data) = line.strip_prefix("data: ") else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        let ty = v.get("type").and_then(|t| t.as_str()).unwrap_or("");
        match ty {
            "content_block_delta" => {
                if let Some(delta) = v.pointer("/delta/text").and_then(|t| t.as_str()) {
                    if !delta.is_empty() {
                        text.push_str(delta);
                        on_delta(delta);
                    }
                }
            }
            "message_delta" => {
                output_tokens = v
                    .pointer("/usage/output_tokens")
                    .and_then(|n| n.as_u64())
                    .or(output_tokens);
            }
            "message_start" => {
                input_tokens = v
                    .pointer("/message/usage/input_tokens")
                    .and_then(|n| n.as_u64())
                    .or(input_tokens);
            }
            "message_stop" => break,
            _ => {}
        }
    }
    if text.is_empty() {
        return Err("anthropic stream produced no content".into());
    }
    Ok(ChatResult {
        text,
        latency_ms: start.elapsed().as_millis(),
        input_tokens,
        output_tokens,
        raw: json!({ "streamed": true, "family": "anthropic" }),
        streamed: true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_both_families() {
        let a = build_chat_request("anthropic", "m", "hi").unwrap();
        assert!(a.get("messages").is_some());
        let o = build_chat_request("openai", "m", "hi").unwrap();
        assert_eq!(o["messages"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn refuses_fault_text_before_http() {
        let bad = "NO_IPC: Tauri IPC is not available in this page";
        let err = chat("openai", "http://127.0.0.1:1/v1", "qwen-plus", bad, "hi").unwrap_err();
        assert_eq!(err, gade_platform::secrets::BAD_API_KEY_MESSAGE);
        let err = chat(
            "anthropic",
            "http://127.0.0.1:1",
            "qwen-plus",
            "PROVIDER: provider HTTP error: Bad Header: invalid header",
            "hi",
        )
        .unwrap_err();
        assert_eq!(err, gade_platform::secrets::BAD_API_KEY_MESSAGE);
    }
}
