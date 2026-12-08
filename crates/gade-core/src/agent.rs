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
/// One user message may trigger this many extra model calls after a tool result.
pub const MAX_FOLLOWUPS: u32 = 2;

pub fn should_follow_up(outcome: &str, followups_done: u32) -> bool {
    outcome == "ran" && followups_done < MAX_FOLLOWUPS
}

pub fn followup_after_tool(user: &str, tool: &str, result: &str) -> String {
    format!(
        "The user asked:\n{user}\n\nTool {tool} returned:\n{result}\n\nContinue the task. Call one tool the same way, or answer in prose if you are done."
    )
}

pub fn tool_result_for_prompt(value: &Value) -> String {
    let mut clone = value.clone();
    if let Some(obj) = clone.as_object_mut() {
        obj.remove("preview_bmp_base64");
    }
    let raw = serde_json::to_string(&clone).unwrap_or_default();
    raw.chars().take(2000).collect()
}

pub const SYSTEM_PROMPT: &str = "\
You are GADE's coding agent on the user's machine. \
Answer in plain prose. When you need one tool, end the reply with a single JSON object and nothing after it. \
Tools: read_file {path}, list_dir {path}, search {query}, memory_get, git_status, git_diff, \
exec {command}, computer_screenshot, computer_click {x,y}, computer_type {text}, computer_key {key}, \
propose_edit {path,content}. \
Exec and computer actions may wait for approval. Do not invent tools. One tool per reply.";

/// Pull the first `{"tool":...}` object out of a model reply, including a fenced block.
pub fn extract_tool_call(text: &str) -> Option<ToolRequest> {
    if let Some(fenced) = fenced_block(text) {
        if let Some(req) = tool_from_json(fenced) {
            return Some(req);
        }
    }
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            if let Some(end) = matching_brace(text, i) {
                if let Some(req) = tool_from_json(&text[i..=end]) {
                    return Some(req);
                }
            }
        }
        i += 1;
    }
    None
}

fn fenced_block(text: &str) -> Option<&str> {
    let start = text.find("```")?;
    let rest = &text[start + 3..];
    let rest = rest.trim_start_matches("json").trim_start_matches('\n');
    let end = rest.find("```")?;
    Some(rest[..end].trim())
}

fn matching_brace(text: &str, open: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    let mut in_str = false;
    let mut escape = false;
    for (idx, byte) in bytes.iter().enumerate().skip(open) {
        if in_str {
            if escape {
                escape = false;
            } else if *byte == b'\\' {
                escape = true;
            } else if *byte == b'"' {
                in_str = false;
            }
            continue;
        }
        match *byte {
            b'"' => in_str = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(idx);
                }
            }
            _ => {}
        }
    }
    None
}

fn tool_from_json(raw: &str) -> Option<ToolRequest> {
    let value: Value = serde_json::from_str(raw).ok()?;
    let name = value.get("tool").and_then(|t| t.as_str())?.to_string();
    if name.is_empty() {
        return None;
    }
    Some(ToolRequest { name, args: value })
}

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

pub(crate) fn proposals_from_tool(tool: &ToolRequest) -> Result<Vec<ProposalDraft>, String> {
    parse_propose_json(&tool.args)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_a_fenced_tool_call() {
        let text = "I'll read it.\n```json\n{\"tool\":\"read_file\",\"path\":\"src/main.rs\"}\n```";
        let tool = extract_tool_call(text).unwrap();
        assert_eq!(tool.name, "read_file");
        assert_eq!(tool.args["path"], "src/main.rs");
    }

    #[test]
    fn extracts_a_bare_tool_object() {
        let text = "click {\"tool\":\"computer_click\",\"x\":12,\"y\":40} thanks";
        let tool = extract_tool_call(text).unwrap();
        assert_eq!(tool.name, "computer_click");
        assert_eq!(tool.args["x"], 12);
    }

    #[test]
    fn ignores_prose_without_a_tool() {
        assert!(extract_tool_call("No tool here, just {not json").is_none());
    }

    #[test]
    fn followup_stops_after_the_cap_and_on_approval() {
        assert!(should_follow_up("ran", 0));
        assert!(should_follow_up("ran", 1));
        assert!(!should_follow_up("ran", 2));
        assert!(!should_follow_up("pending", 0));
        assert!(!should_follow_up("denied", 0));
        let prompt = followup_after_tool("fix the test", "read_file", "{\"path\":\"a.rs\"}");
        assert!(prompt.contains("fix the test"));
        assert!(prompt.contains("read_file"));
        let trimmed = tool_result_for_prompt(&json!({"preview_bmp_base64": "abc", "path": "shot.bmp"}));
        assert!(!trimmed.contains("abc"));
        assert!(trimmed.contains("shot.bmp"));
    }
}
