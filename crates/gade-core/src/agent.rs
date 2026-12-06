//! Local stub agent for M2–M4. Real providers arrive in M5.
//!
//! Understands a small command language so Chat/Review can be tested without a network:
//! - `search <query>`
//! - `read <path>`
//! - `propose <path>` then a fenced ``` block with the new file body
//! - JSON: `{"tool":"propose"| "exec" | "read_file" | …}`

use crate::search::{run_search, SearchParams};
use serde_json::{json, Value};
use std::path::Path;

#[derive(Debug, Clone)]
pub struct ProposalDraft {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct ToolRequest {
    pub name: String,
    pub args: Value,
}

#[derive(Debug)]
pub struct AgentTurn {
    pub reply: String,
    pub proposals: Vec<ProposalDraft>,
    pub tool: Option<ToolRequest>,
}

pub fn run_stub(
    mode: &str,
    text: &str,
    root: &Path,
    excludes: &[String],
) -> Result<AgentTurn, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("empty message".into());
    }

    // Explicit JSON tool form for tests: {"tool":"propose"|"exec"|…}
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        if let Some(tool) = v.get("tool").and_then(|t| t.as_str()) {
            match tool {
                "propose" | "propose_edit" => {
                    if mode == "chat" {
                        return Ok(AgentTurn {
                            reply: "Chat mode cannot propose edits. Switch to Review.".into(),
                            proposals: vec![],
                            tool: None,
                        });
                    }
                    let proposals = parse_propose_json(&v)?;
                    let listed = proposals
                        .iter()
                        .map(|p| p.path.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    return Ok(AgentTurn {
                        reply: format!("Proposed edit to {listed}."),
                        proposals,
                        tool: None,
                    });
                }
                "exec" => {
                    let command = v
                        .get("command")
                        .and_then(|c| c.as_str())
                        .ok_or("exec needs command")?
                        .to_string();
                    return Ok(AgentTurn {
                        reply: format!("Requested exec: {command}"),
                        proposals: vec![],
                        tool: Some(ToolRequest {
                            name: "exec".into(),
                            args: json!({ "command": command }),
                        }),
                    });
                }
                other => {
                    return Ok(AgentTurn {
                        reply: format!("Requested tool {other}."),
                        proposals: vec![],
                        tool: Some(ToolRequest {
                            name: other.into(),
                            args: v,
                        }),
                    });
                }
            }
        }
    }

    if let Some(q) = trimmed.strip_prefix("search ") {
        let sp = SearchParams {
            query: q.trim().to_string(),
            case_sensitive: false,
            whole_word: false,
            is_regex: false,
            include: None,
            exclude: None,
        };
        let mut lines = Vec::new();
        let _hits = run_search(root, excludes, &sp, |hit| {
            if crate::policy::denied_secret_path(&hit.path).is_some() {
                return;
            }
            lines.push(format!("{}:{}: {}", hit.path, hit.line, hit.preview));
        })?;
        return Ok(AgentTurn {
            reply: format!("Found {} hit(s):\n{}", lines.len(), lines.join("\n")),
            proposals: vec![],
            tool: None,
        });
    }

    if let Some(path) = trimmed.strip_prefix("read ") {
        let path = path.trim();
        if let Some(reason) = crate::policy::denied_secret_path(path) {
            return Ok(AgentTurn {
                reply: reason,
                proposals: vec![],
                tool: None,
            });
        }
        let full = root.join(path);
        let body = std::fs::read_to_string(&full).map_err(|e| e.to_string())?;
        let preview: String = body.chars().take(2000).collect();
        return Ok(AgentTurn {
            reply: format!("Contents of {path}:\n```\n{preview}\n```"),
            proposals: vec![],
            tool: None,
        });
    }

    if let Some(rest) = trimmed.strip_prefix("propose ") {
        if mode == "chat" {
            return Ok(AgentTurn {
                reply: "Chat mode cannot propose edits. Switch to Review.".into(),
                proposals: vec![],
                tool: None,
            });
        }
        let (path, content) = parse_propose(rest)?;
        return Ok(AgentTurn {
            reply: format!("Proposed edit to {path}."),
            proposals: vec![ProposalDraft { path, content }],
            tool: None,
        });
    }

    Ok(AgentTurn {
        reply: format!(
            "Stub agent ({mode}). Try `search <q>`, `read <path>`, `propose <path>` with a fenced body, or JSON `{{\"tool\":\"exec\",\"command\":\"…\"}}`."
        ),
        proposals: vec![],
        tool: None,
    })
}

fn parse_propose(rest: &str) -> Result<(String, String), String> {
    let rest = rest.trim();
    let (path, after) = if let Some(i) = rest.find('\n') {
        (&rest[..i], &rest[i + 1..])
    } else {
        return Err("propose needs a fenced content block".into());
    };
    let path = path.trim().to_string();
    let after = after.trim();
    let body = if let Some(inner) = after.strip_prefix("```") {
        let inner = inner.trim_start_matches(|c: char| c.is_ascii_alphabetic());
        let inner = inner.trim_start_matches('\n');
        let end = inner.rfind("```").ok_or("missing closing fence")?;
        inner[..end].to_string()
    } else {
        after.to_string()
    };
    Ok((path, body))
}

pub fn mode_rank(mode: &str) -> u8 {
    match mode {
        "chat" => 0,
        "review" => 1,
        "semi" => 2,
        "full" => 3,
        _ => 0,
    }
}

pub fn validate_mode(mode: &str) -> bool {
    matches!(mode, "chat" | "review" | "semi" | "full")
}

/// True when the user message is the local stub DSL / JSON tool form (no live model needed).
pub fn is_stub_command(text: &str) -> bool {
    let t = text.trim();
    if t.starts_with("search ") || t.starts_with("read ") || t.starts_with("propose ") {
        return true;
    }
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        if v.get("tool").and_then(|x| x.as_str()).is_some() {
            return true;
        }
    }
    false
}

pub fn mode_capabilities(mode: &str) -> Value {
    json!({
        "mode": mode,
        "can_read": true,
        "can_search": true,
        "can_propose": mode != "chat",
        "writes_to_disk": matches!(mode, "semi" | "full"),
        "plan_writes": false,
        "commands_ask": matches!(mode, "review" | "semi"),
        "commands_allow": mode == "full",
        "exec_tier": "direct",
        "sandboxed_available": gade_platform::sandbox::available(),
        "sandboxed_status": gade_platform::sandbox::STATUS_CODE,
    })
}

fn parse_propose_json(v: &Value) -> Result<Vec<ProposalDraft>, String> {
    if let Some(edits) = v.get("edits").and_then(|e| e.as_array()) {
        if edits.is_empty() {
            return Err("propose edits is empty".into());
        }
        let mut out = Vec::new();
        for edit in edits {
            let path = edit
                .get("path")
                .and_then(|p| p.as_str())
                .ok_or("propose edit needs path")?
                .to_string();
            let content = edit
                .get("content")
                .and_then(|p| p.as_str())
                .ok_or("propose edit needs content")?
                .to_string();
            out.push(ProposalDraft { path, content });
        }
        return Ok(out);
    }
    let path = v
        .get("path")
        .and_then(|p| p.as_str())
        .ok_or("propose needs path")?
        .to_string();
    let content = v
        .get("content")
        .and_then(|p| p.as_str())
        .ok_or("propose needs content")?
        .to_string();
    Ok(vec![ProposalDraft { path, content }])
}
