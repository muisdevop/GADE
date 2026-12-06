//! Thin attach handshake for a future client.
//!
//! Newline-delimited JSON, same shape as the rest of the core. This is not an
//! ACP process launcher and it does not start Claude or any other external agent.

use serde_json::{json, Value};

pub trait Engine {
    fn id(&self) -> &'static str;
    fn family(&self) -> &'static str;
}

pub struct StubEngine;
pub struct QwenEngine;

impl Engine for StubEngine {
    fn id(&self) -> &'static str {
        "stub"
    }
    fn family(&self) -> &'static str {
        "local"
    }
}

impl Engine for QwenEngine {
    fn id(&self) -> &'static str {
        "qwencloud"
    }
    fn family(&self) -> &'static str {
        "openai-compatible"
    }
}

fn engine_row(engine: &dyn Engine) -> Value {
    json!({ "id": engine.id(), "family": engine.family() })
}

pub fn handshake(params: &Value) -> Value {
    let client = params.get("client").and_then(|v| v.as_str()).unwrap_or("");
    let requested = params.get("protocol").and_then(|v| v.as_u64()).unwrap_or(1);
    let engines = vec![
        engine_row(&StubEngine),
        engine_row(&QwenEngine),
    ];
    json!({
        "protocol": "gade-acp",
        "version": 1,
        "compatible": requested == 1,
        "client": client,
        "methods": ["acp.hello", "acp.handshake", "acp.session"],
        "engines": engines,
        "note": "Send newline-delimited JSON to this core. Completion stays on providers.chat. GADE does not launch an external ACP or Claude process.",
    })
}

pub fn session_view(session: &str, project: &str, worktree: Option<&str>) -> Value {
    json!({
        "protocol": "gade-acp",
        "version": 1,
        "session": session,
        "project": project,
        "worktree": worktree,
        "attached": true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handshake_lists_stub_and_qwen_only() {
        let body = handshake(&json!({ "client": "future", "protocol": 1 }));
        assert_eq!(body["protocol"], "gade-acp");
        assert_eq!(body["compatible"], true);
        let ids: Vec<&str> = body["engines"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|row| row["id"].as_str())
            .collect();
        assert_eq!(ids, ["stub", "qwencloud"]);
        let note = body["note"].as_str().unwrap();
        assert!(note.contains("does not launch"));
        assert!(!note.to_lowercase().contains("claude launcher"));
    }
}
