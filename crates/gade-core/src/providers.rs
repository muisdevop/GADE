//! Provider protocol families (M5+). Anthropic + OpenAI request shapes and live HTTPS.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read};
use std::time::Instant;

/// Text model on both Token Plan Individual and Team allowlists, and the id used
/// in the QwenCloud OpenAI-compatible and Anthropic Messages examples.
const TOKEN_PLAN_MODEL: &str = "qwen3.7-plus";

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
            "default_model": TOKEN_PLAN_MODEL,
            "auth": "bearer",
            "secret_name": "provider-qwencloud",
        }),
        json!({
            "id": "qwencloud-anthropic",
            "family": "anthropic",
            "label": "Qwen Anthropic",
            "default_endpoint": "https://token-plan.maas.qwencloudapi.com/apps/anthropic",
            "default_model": TOKEN_PLAN_MODEL,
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
            "system": crate::agent::SYSTEM_PROMPT,
            "messages": [{ "role": "user", "content": user_text }],
        })),
        "openai" => Ok(json!({
            "model": model,
            "messages": [
                { "role": "system", "content": crate::agent::SYSTEM_PROMPT },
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
    let model = canonical_chat_model(endpoint, model);
    match family {
        "openai" => chat_openai_stream(endpoint, &model, api_key, user_text, &mut on_delta),
        "anthropic" => chat_anthropic_stream(endpoint, &model, api_key, user_text, &mut on_delta),
        other => Err(format!("unknown provider family: {other}")),
    }
}

/// Token Plan rejects `qwen-plus` with 404 `model_not_found`. That id remains valid
/// on pay-as-you-go. Only the Token Plan host is rewritten to [`TOKEN_PLAN_MODEL`].
pub fn canonical_chat_model(endpoint: &str, model: &str) -> String {
    if token_plan_host(endpoint) && model == "qwen-plus" {
        TOKEN_PLAN_MODEL.to_string()
    } else {
        model.to_string()
    }
}

fn token_plan_host(endpoint: &str) -> bool {
    let rest = endpoint
        .strip_prefix("https://")
        .or_else(|| endpoint.strip_prefix("http://"))
        .unwrap_or(endpoint);
    let host = rest.split('/').next().unwrap_or("");
    let host = host.split('@').next_back().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    host.eq_ignore_ascii_case("token-plan.maas.qwencloudapi.com")
}

/// OpenAI-compatible Chat Completions path.
/// Token Plan base URL ends at `/compatible-mode/v1`.
fn openai_chat_url(endpoint: &str) -> String {
    let base = endpoint.trim_end_matches('/');
    if base.ends_with("/chat/completions") {
        base.to_string()
    } else {
        format!("{base}/chat/completions")
    }
}

/// Anthropic Messages path. Documented base URL ends at `/apps/anthropic`, not `/v1`.
/// A base that already ends in `/v1` only gains `/messages`.
fn anthropic_messages_url(endpoint: &str) -> String {
    let base = endpoint.trim_end_matches('/');
    if base.ends_with("/v1/messages") {
        base.to_string()
    } else if base.ends_with("/v1") {
        format!("{base}/messages")
    } else {
        format!("{base}/v1/messages")
    }
}

fn provider_failure(err: ureq::Error, api_key: &str) -> String {
    match err {
        ureq::Error::Status(code, response) => {
            let url = response.get_url().to_string();
            let body = read_body(response, 2048);
            let mut msg = format!(
                "provider HTTP {code} {url}: {}",
                redact_truncate(&body, api_key, 480)
            );
            if code == 401 || code == 403 {
                msg.push(' ');
                msg.push_str(&auth_guidance(&url, api_key));
            }
            msg
        }
        ureq::Error::Transport(err) => format!(
            "provider HTTP error: {}",
            redact_truncate(&err.to_string(), api_key, 480)
        ),
    }
}

/// 401/403 text for the Qwen Cloud Token Plan. Describes key shape only.
/// The secret itself is never copied into the message.
fn auth_guidance(url: &str, api_key: &str) -> String {
    let token_plan = url.contains("token-plan.maas.qwencloudapi.com");
    let anthropic = url.contains("/apps/anthropic");
    let shape = key_shape_hint(api_key);
    if token_plan {
        let path = if anthropic {
            "This request used the Anthropic-compatible path (x-api-key)."
        } else {
            "This request used the OpenAI-compatible path (Authorization: Bearer)."
        };
        format!(
            "Qwen Cloud Token Plan rejected this key. Token Plan is Singapore-only and uses its own endpoint (https://token-plan.maas.qwencloudapi.com, no region id in the host) with a dedicated key whose prefix is sk-sp-. Pay-as-you-go keys (sk-ws- or a legacy sk- prefix) and regional hosts such as ap-southeast-1.maas.qwencloudapi.com are a different product and will not authenticate here. {shape} OpenAI-compatible calls use Authorization: Bearer against /compatible-mode/v1. Anthropic-compatible calls use x-api-key against /apps/anthropic, not Bearer. {path} A 401 after the right prefix usually means the key was revoked, copied incompletely, or created while the console was in a region other than Singapore."
        )
    } else if url.contains(".maas.qwencloudapi.com")
        || url.contains(".maas.aliyuncs.com")
        || url.contains("dashscope")
    {
        format!(
            "Qwen Cloud rejected this key. Pay-as-you-go keys only work on the regional host where they were created, and Token Plan sk-sp- keys only work on token-plan.maas.qwencloudapi.com. Do not mix the two. {shape}"
        )
    } else {
        "The provider rejected this credential. Check that the key matches this endpoint and auth scheme (Bearer for OpenAI-compatible, x-api-key for Anthropic-compatible).".into()
    }
}

fn key_shape_hint(api_key: &str) -> &'static str {
    if api_key.starts_with("sk-sp-") {
        "The stored key has the Token Plan prefix."
    } else if api_key.starts_with("sk-ws-") {
        "The stored key has the pay-as-you-go prefix sk-ws-, not the Token Plan prefix sk-sp-."
    } else if api_key.starts_with("sk-") {
        "The stored key has an sk- prefix that is not sk-sp-. That shape is pay-as-you-go or another vendor, not Token Plan."
    } else if api_key.is_empty() {
        "No key was sent."
    } else {
        "The stored key does not use the Token Plan prefix sk-sp-."
    }
}

/// OpenAI Chat Completions body. Token Plan always streams: Qwen Cloud documents
/// that several models (Qwen3 open-source, QwQ, QVQ, Qwen3.5-Omni, Qwen3-Omni-Flash)
/// accept only `stream: true`, and Token Plan text chat uses the same compatible-mode API.
pub fn openai_request_body(endpoint: &str, model: &str, user_text: &str) -> Result<Value, String> {
    let mut body = build_chat_request("openai", model, user_text)?;
    if let Some(obj) = body.as_object_mut() {
        obj.insert("stream".into(), Value::Bool(true));
        if token_plan_host(endpoint) {
            obj.insert(
                "stream_options".into(),
                json!({ "include_usage": true }),
            );
        }
    }
    Ok(body)
}

fn read_body(response: ureq::Response, cap: u64) -> String {
    let mut reader = response.into_reader().take(cap);
    let mut buf = Vec::new();
    match reader.read_to_end(&mut buf) {
        Ok(_) => String::from_utf8_lossy(&buf).into_owned(),
        Err(err) => format!("(unreadable body: {err})"),
    }
}

fn redact_truncate(text: &str, secret: &str, max_chars: usize) -> String {
    let mut cleaned = text.replace('\0', "");
    if secret.len() >= 12 {
        cleaned = cleaned.replace(secret, "[redacted]");
    }
    let trimmed = cleaned.trim();
    let mut out: String = trimmed.chars().take(max_chars).collect();
    if trimmed.chars().count() > max_chars {
        out.push('…');
    }
    if out.is_empty() {
        "(empty body)".into()
    } else {
        out
    }
}

fn stream_error_message(value: &Value) -> Option<String> {
    if let Some(message) = value
        .pointer("/error/message")
        .and_then(|m| m.as_str())
        .filter(|m| !m.is_empty())
    {
        return Some(message.to_string());
    }
    value
        .get("error")
        .and_then(|e| e.as_str())
        .filter(|m| !m.is_empty())
        .map(str::to_string)
}

fn chat_openai_stream(
    endpoint: &str,
    model: &str,
    api_key: &str,
    user_text: &str,
    on_delta: &mut dyn FnMut(&str),
) -> Result<ChatResult, String> {
    let body = openai_request_body(endpoint, model, user_text)?;
    let start = Instant::now();
    let url = openai_chat_url(endpoint);
    let mut req = ureq::post(&url)
        .set("content-type", "application/json")
        .set("accept", "text/event-stream");
    if !api_key.is_empty() {
        req = req.set("authorization", &format!("Bearer {api_key}"));
    }
    let resp = req
        .send_json(body)
        .map_err(|e| provider_failure(e, api_key))?;
    let content_type = resp
        .header("content-type")
        .unwrap_or("")
        .to_ascii_lowercase();
    if content_type.contains("application/json") && !content_type.contains("event-stream") {
        return parse_openai_json(resp, api_key, start);
    }
    let mut reader = resp.into_reader();
    let buffered = BufReader::new(&mut reader);
    let mut text = String::new();
    let mut input_tokens = None;
    let mut output_tokens = None;
    let mut stream_fault: Option<String> = None;
    let mut first_payload = String::new();
    for line in buffered.lines() {
        let line = line.map_err(|e| {
            format!(
                "stream read: {}",
                redact_truncate(&e.to_string(), api_key, 240)
            )
        })?;
        let Some(data) = line.strip_prefix("data: ") else {
            continue;
        };
        if data.trim() == "[DONE]" {
            break;
        }
        if first_payload.is_empty() {
            first_payload = redact_truncate(data, api_key, 240);
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        if let Some(message) = stream_error_message(&v) {
            stream_fault = Some(message);
            break;
        }
        if let Some(prompt) = v.pointer("/usage/prompt_tokens").and_then(|n| n.as_u64()) {
            input_tokens = Some(prompt);
        }
        if let Some(completion) = v
            .pointer("/usage/completion_tokens")
            .and_then(|n| n.as_u64())
        {
            output_tokens = Some(completion);
        }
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
        if let Some(fault) = stream_fault {
            return Err(format!(
                "provider stream error: {}",
                redact_truncate(&fault, api_key, 480)
            ));
        }
        if first_payload.is_empty() {
            return Err("openai stream produced no content".into());
        }
        return Err(format!(
            "openai stream produced no content: {first_payload}"
        ));
    }
    Ok(ChatResult {
        text,
        latency_ms: start.elapsed().as_millis(),
        input_tokens,
        output_tokens,
        raw: json!({ "streamed": true, "family": "openai" }),
        streamed: true,
    })
}

fn parse_openai_json(
    response: ureq::Response,
    api_key: &str,
    start: Instant,
) -> Result<ChatResult, String> {
    let body = read_body(response, 65_536);
    let v: Value = serde_json::from_str(&body).map_err(|_| {
        format!(
            "openai response was not SSE or JSON: {}",
            redact_truncate(&body, api_key, 240)
        )
    })?;
    if let Some(message) = stream_error_message(&v) {
        return Err(format!(
            "provider stream error: {}",
            redact_truncate(&message, api_key, 480)
        ));
    }
    let text = v
        .pointer("/choices/0/message/content")
        .and_then(|c| c.as_str())
        .unwrap_or("")
        .to_string();
    if text.is_empty() {
        return Err(format!(
            "openai response produced no content: {}",
            redact_truncate(&body, api_key, 240)
        ));
    }
    Ok(ChatResult {
        text,
        latency_ms: start.elapsed().as_millis(),
        input_tokens: v.pointer("/usage/prompt_tokens").and_then(|n| n.as_u64()),
        output_tokens: v
            .pointer("/usage/completion_tokens")
            .and_then(|n| n.as_u64()),
        raw: json!({ "streamed": false, "family": "openai" }),
        streamed: false,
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
    let url = anthropic_messages_url(endpoint);
    let resp = ureq::post(&url)
        .set("content-type", "application/json")
        .set("x-api-key", api_key)
        .set("anthropic-version", "2023-06-01")
        .set("accept", "text/event-stream")
        .send_json(body)
        .map_err(|e| provider_failure(e, api_key))?;
    let mut reader = resp.into_reader();
    let buffered = BufReader::new(&mut reader);
    let mut text = String::new();
    let mut input_tokens = None;
    let mut output_tokens = None;
    let mut stream_fault: Option<String> = None;
    let mut first_payload = String::new();
    for line in buffered.lines() {
        let line = line.map_err(|e| {
            format!(
                "stream read: {}",
                redact_truncate(&e.to_string(), api_key, 240)
            )
        })?;
        let Some(data) = line.strip_prefix("data: ") else {
            continue;
        };
        if first_payload.is_empty() {
            first_payload = redact_truncate(data, api_key, 240);
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        if let Some(message) = stream_error_message(&v) {
            stream_fault = Some(message);
            break;
        }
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
        if let Some(fault) = stream_fault {
            return Err(format!(
                "provider stream error: {}",
                redact_truncate(&fault, api_key, 480)
            ));
        }
        if first_payload.is_empty() {
            return Err("anthropic stream produced no content".into());
        }
        return Err(format!(
            "anthropic stream produced no content: {first_payload}"
        ));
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

    #[test]
    fn token_plan_urls_and_model_match_docs() {
        let openai = "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1";
        let anthropic = "https://token-plan.maas.qwencloudapi.com/apps/anthropic";
        assert_eq!(
            openai_chat_url(openai),
            "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1/chat/completions"
        );
        assert_eq!(
            anthropic_messages_url(anthropic),
            "https://token-plan.maas.qwencloudapi.com/apps/anthropic/v1/messages"
        );
        assert_eq!(
            anthropic_messages_url("https://token-plan.maas.qwencloudapi.com/apps/anthropic/v1"),
            "https://token-plan.maas.qwencloudapi.com/apps/anthropic/v1/messages"
        );
        assert_eq!(canonical_chat_model(openai, "qwen-plus"), "qwen3.7-plus");
        assert_eq!(canonical_chat_model(anthropic, "qwen-plus"), "qwen3.7-plus");
        assert_eq!(
            canonical_chat_model(
                "https://ap-southeast-1.maas.qwencloudapi.com/compatible-mode/v1",
                "qwen-plus"
            ),
            "qwen-plus"
        );
        let qwen = builtins()
            .into_iter()
            .find(|b| b["id"] == "qwencloud")
            .unwrap();
        assert_eq!(qwen["default_model"], "qwen3.7-plus");
        assert_eq!(qwen["auth"], "bearer");
        let qwen_anthropic = builtins()
            .into_iter()
            .find(|b| b["id"] == "qwencloud-anthropic")
            .unwrap();
        assert_eq!(qwen_anthropic["default_model"], "qwen3.7-plus");
        assert_eq!(qwen_anthropic["auth"], "x-api-key");
    }

    #[test]
    fn http_error_includes_body_and_redacts_secret() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let secret = "sk-sp-test-secret-value";
        let body = format!(
            r#"{{"error":{{"message":"Model not exist. key={secret}","code":"model_not_found"}}}}"#
        );
        let payload = body.clone();
        let server = std::thread::spawn(move || {
            use std::io::{Read, Write};
            let (mut sock, _) = listener.accept().unwrap();
            sock.set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 1024];
            loop {
                let n = sock.read(&mut tmp).unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&tmp[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            let resp = format!(
                "HTTP/1.1 404 Not Found\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
                payload.len()
            );
            sock.write_all(resp.as_bytes()).unwrap();
        });
        let err = chat(
            "openai",
            &format!("http://{addr}/v1"),
            "qwen3.7-plus",
            secret,
            "hi",
        )
        .unwrap_err();
        server.join().unwrap();
        assert!(err.contains("provider HTTP 404"), "{err}");
        assert!(err.contains("model_not_found"), "{err}");
        assert!(err.contains("[redacted]"), "{err}");
        assert!(!err.contains(secret), "{err}");
    }

    #[test]
    fn token_plan_streams_and_requests_usage() {
        let endpoint = "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1";
        let body = openai_request_body(endpoint, "qwen3.7-plus", "hi").unwrap();
        assert_eq!(body["stream"], true);
        assert_eq!(body["stream_options"]["include_usage"], true);
        assert_eq!(body["model"], "qwen3.7-plus");
        let other = openai_request_body("https://api.openai.com/v1", "gpt-4.1", "hi").unwrap();
        assert_eq!(other["stream"], true);
        assert!(other.get("stream_options").is_none());
    }

    #[test]
    fn token_plan_401_explains_key_shape_without_echoing_secret() {
        let secret = "sk-ws-payg-secret-value";
        let guide = auth_guidance(
            "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1/chat/completions",
            secret,
        );
        assert!(guide.contains("sk-sp-"), "{guide}");
        assert!(guide.contains("Singapore"), "{guide}");
        assert!(guide.contains("Bearer"), "{guide}");
        assert!(guide.contains("pay-as-you-go prefix"), "{guide}");
        assert!(guide.contains("OpenAI-compatible path"), "{guide}");
        assert!(!guide.contains(secret), "{guide}");
        assert!(!guide.contains("payg-secret-value"), "{guide}");
        let regional = auth_guidance(
            "https://ap-southeast-1.maas.qwencloudapi.com/compatible-mode/v1/chat/completions",
            "sk-sp-plan-secret-value",
        );
        assert!(regional.contains("Do not mix"), "{regional}");
        assert!(!regional.contains("plan-secret-value"), "{regional}");
    }

    fn configured_qwen_key() -> Option<String> {
        if let Ok(raw) = std::env::var("GADE_QWEN_API_KEY") {
            let key = raw.trim().to_string();
            if !key.is_empty() && !gade_platform::secrets::looks_like_error_secret(&key) {
                return Some(key);
            }
        }
        match gade_platform::secrets::get("provider-qwencloud") {
            Ok(Some(key)) if !gade_platform::secrets::looks_like_error_secret(&key) => Some(key),
            _ => None,
        }
    }

    #[test]
    #[ignore = "live Token Plan call; set GADE_QWEN_API_KEY or the provider-qwencloud keystore entry"]
    fn live_token_plan_if_configured() {
        let key = configured_qwen_key();
        let Some(key) = key else {
            eprintln!("live Token Plan skipped: no GADE_QWEN_API_KEY and no usable keystore entry");
            return;
        };
        let result = chat(
            "openai",
            "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1",
            "qwen3.7-plus",
            &key,
            "Reply with the single word pong.",
        );
        match result {
            Ok(chat) => {
                assert!(!chat.text.trim().is_empty());
                assert!(chat.streamed || !chat.text.is_empty());
            }
            Err(err) => {
                assert!(!err.contains(&key), "{err}");
                panic!("live Token Plan chat failed: {err}");
            }
        }
    }
}
