//! Session snapshot/restore, context compaction, and diagnostics (R0.2).

use crate::diagnostics::{self, diag_json};
use crate::tools::run_exec_timed;
use crate::State;
use serde_json::{json, Value};
use std::path::Path;

const CONTEXT_BUDGET_CHARS: usize = 12_000;
const INFLIGHT_META: &str = "inflight_tool";

impl State {
    pub(crate) fn session_snapshot(&mut self) -> Result<Value, (String, String)> {
        let direct_ack = self.direct_ack;
        let (session, mode, last_seq, chat_cursor, proposal_n, approval_n, turn_json) = {
            let opened = self.workspace()?;
            let session = opened.session_id.clone();
            let mode = opened.db.mode()?;
            let last_seq = opened.next_seq;
            let messages = opened.db.list_messages(&session, 500)?;
            let chat_cursor = messages
                .last()
                .and_then(|m| m.get("id"))
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let proposals = opened.db.list_proposals(Some("pending"))?;
            let approvals = opened.db.list_approvals(Some("pending"))?;
            let turn = json!({
                "pending_proposals": proposal_ids(&proposals),
                "pending_approvals": proposal_ids(&approvals),
                "direct_ack": direct_ack,
                "cancelled": false,
            });
            let turn_json =
                serde_json::to_string(&turn).map_err(|e| ("IO".to_string(), e.to_string()))?;
            (
                session,
                mode,
                last_seq,
                chat_cursor,
                proposals.len(),
                approvals.len(),
                turn_json,
            )
        };
        self.workspace()?.db.save_snapshot(
            &session,
            &mode,
            last_seq,
            chat_cursor.as_deref(),
            &turn_json,
        )?;
        Ok(json!({
            "session": session,
            "mode": mode,
            "last_seq": last_seq,
            "chat_cursor": chat_cursor,
            "pending_proposals": proposal_n,
            "pending_approvals": approval_n,
        }))
    }

    pub(crate) fn session_restore(&mut self) -> Result<Value, (String, String)> {
        let session = self.workspace()?.session_id.clone();
        let snap = self.workspace()?.db.load_snapshot(&session)?.ok_or((
            "NO_SNAPSHOT".into(),
            "no session snapshot to restore".to_string(),
        ))?;
        let mode = snap
            .get("mode")
            .and_then(|v| v.as_str())
            .unwrap_or("chat")
            .to_string();
        if crate::agent::validate_mode(&mode) {
            self.workspace()?.db.set_mode(&mode)?;
        }
        let direct_ack = snap
            .pointer("/turn/direct_ack")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        self.direct_ack = direct_ack;
        self.cancelled
            .store(false, std::sync::atomic::Ordering::SeqCst);
        self.turn_allow.clear();
        let proposals = self.workspace()?.db.list_proposals(Some("pending"))?;
        let approvals = self.workspace()?.db.list_approvals(Some("pending"))?;
        let messages = self.workspace()?.db.list_messages(&session, 200)?;
        let interrupted = self.interrupt_inflight_tools()?;
        self.emit(
            "session.restored",
            None,
            json!({
                "mode": mode,
                "pending_proposals": proposals.len(),
                "pending_approvals": approvals.len(),
                "replayed": false,
                "interrupted_tools": interrupted.len(),
            }),
        )?;
        Ok(json!({
            "restored": true,
            "mode": mode,
            "last_seq": snap.get("last_seq"),
            "chat_cursor": snap.get("chat_cursor"),
            "cancelled": false,
            "direct_ack": direct_ack,
            "pending_proposals": proposals,
            "pending_approvals": approvals,
            "messages": messages,
            "replayed": false,
            "interrupted_tools": interrupted,
        }))
    }

    /// A tool that was running when the process died stays marked in meta.
    /// Restore records that it was interrupted and does not run it again.
    fn interrupt_inflight_tools(&mut self) -> Result<Vec<Value>, (String, String)> {
        let raw = self
            .workspace()?
            .db
            .meta_get(INFLIGHT_META)?
            .unwrap_or_default();
        if raw.trim().is_empty() {
            return Ok(Vec::new());
        }
        let parsed: Value =
            serde_json::from_str(&raw).unwrap_or_else(|_| json!({ "tool": "unknown" }));
        let tool = parsed
            .get("tool")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        self.workspace()?.db.meta_set(INFLIGHT_META, "")?;
        self.emit(
            "tool.interrupted",
            None,
            json!({
                "tool": tool,
                "reason": "session restored; in-flight tool was not re-executed",
                "replayed": false,
            }),
        )?;
        Ok(vec![json!({ "tool": tool, "replayed": false })])
    }

    pub(crate) fn note_inflight(&mut self, name: &str) -> Result<(), (String, String)> {
        let raw = json!({ "tool": name, "status": "running" }).to_string();
        self.workspace()?.db.meta_set(INFLIGHT_META, &raw)?;
        Ok(())
    }

    pub(crate) fn clear_inflight(&mut self) -> Result<(), (String, String)> {
        self.workspace()?.db.meta_set(INFLIGHT_META, "")?;
        Ok(())
    }

    pub(crate) fn record_tool_body(
        &mut self,
        session: &str,
        tool: &str,
        result: &Value,
    ) -> Result<(), (String, String)> {
        let mut body = serde_json::to_string(result).unwrap_or_default();
        if body.chars().count() > 4_000 {
            body = body.chars().take(4_000).collect();
            body.push('…');
        }
        let meta = json!({ "kind": "tool_result", "tool": tool });
        self.workspace()?
            .db
            .add_message(session, "tool", &body, Some(&meta))?;
        Ok(())
    }

    pub(crate) fn snapshot_summary(&self) -> Result<Value, (String, String)> {
        let session = self.workspace()?.session_id.clone();
        match self.workspace()?.db.load_snapshot(&session)? {
            Some(snap) => Ok(json!({
                "available": true,
                "mode": snap.get("mode"),
                "updated_at": snap.get("updated_at"),
                "last_seq": snap.get("last_seq"),
            })),
            None => Ok(json!({ "available": false })),
        }
    }

    /// Compact older turns once the transcript exceeds the hard character budget.
    ///
    /// Tool result bodies are dropped first. Only if the transcript is still over
    /// budget do we replace older turns with a local summary. There is no model
    /// call. The event log is append-only: this function never updates or deletes
    /// events. `context.compacted` is a new event.
    pub(crate) fn compact_context(&mut self) -> Result<(), (String, String)> {
        let session = self.workspace()?.session_id.clone();
        let events_before = self.workspace()?.db.count_events(&session)?;
        let mut msgs = self.workspace()?.db.list_messages(&session, 500)?;
        let total: usize = msgs.iter().map(msg_len).sum();
        if total <= CONTEXT_BUDGET_CHARS || msgs.len() < 2 {
            return Ok(());
        }

        let mut tool_dropped = 0usize;
        let cut = msgs.len().saturating_sub(2);
        for msg in msgs.iter().take(cut) {
            if !is_tool_body(msg) || msg_len(msg) <= 160 {
                continue;
            }
            if msg.pointer("/meta/tool_body").and_then(|v| v.as_str()) == Some("dropped") {
                continue;
            }
            let Some(id) = msg.get("id").and_then(|v| v.as_str()) else {
                continue;
            };
            let mut meta = msg.get("meta").cloned().unwrap_or(json!({}));
            if let Some(obj) = meta.as_object_mut() {
                obj.insert("tool_body".into(), json!("dropped"));
            }
            let tool = msg
                .pointer("/meta/tool")
                .and_then(|v| v.as_str())
                .unwrap_or("tool");
            let stub = format!("[tool output dropped to fit context; tool {tool}]");
            self.workspace()?
                .db
                .update_message_content(id, &stub, Some(&meta))?;
            tool_dropped += 1;
        }
        self.ensure_event_log_intact(&session, events_before)?;

        msgs = self.workspace()?.db.list_messages(&session, 500)?;
        let total: usize = msgs.iter().map(msg_len).sum();
        if total <= CONTEXT_BUDGET_CHARS {
            if tool_dropped > 0 {
                self.emit(
                    "context.compacted",
                    None,
                    json!({
                        "stage": "tool_bodies",
                        "dropped": tool_dropped,
                        "tool_bodies_dropped": tool_dropped,
                        "summary": false,
                        "budget_chars": CONTEXT_BUDGET_CHARS,
                    }),
                )?;
            }
            return Ok(());
        }

        let keep_budget = CONTEXT_BUDGET_CHARS / 2;
        let mut keep_start = msgs.len().saturating_sub(2);
        let mut acc: usize = msgs[keep_start..].iter().map(msg_len).sum();
        while keep_start > 0 {
            let len = msg_len(&msgs[keep_start - 1]);
            if acc + len > keep_budget {
                break;
            }
            keep_start -= 1;
            acc += len;
        }
        if keep_start == 0 {
            if tool_dropped > 0 {
                self.emit(
                    "context.compacted",
                    None,
                    json!({
                        "stage": "tool_bodies",
                        "dropped": tool_dropped,
                        "tool_bodies_dropped": tool_dropped,
                        "summary": false,
                        "budget_chars": CONTEXT_BUDGET_CHARS,
                    }),
                )?;
            }
            return Ok(());
        }
        let dropped = &msgs[..keep_start];
        let mut summary = format!(
            "Compacted {} earlier turns to fit the context budget ({CONTEXT_BUDGET_CHARS} chars).\n",
            dropped.len()
        );
        if tool_dropped > 0 {
            summary.push_str(&format!(
                "Dropped {tool_dropped} old tool output(s) before this summary. No model call.\n"
            ));
        }
        for msg in dropped {
            let role = msg.get("role").and_then(|v| v.as_str()).unwrap_or("?");
            let content = msg.get("content").and_then(|v| v.as_str()).unwrap_or("");
            let preview: String = content.chars().take(100).collect();
            let preview = preview.replace('\n', " ");
            summary.push_str(&format!("- {role}: {preview}\n"));
            if summary.len() > 2_000 {
                summary.push_str("…\n");
                break;
            }
        }
        let created_at = dropped
            .first()
            .and_then(|m| m.get("created_at"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        let ids: Vec<String> = dropped
            .iter()
            .filter_map(|m| m.get("id").and_then(|v| v.as_str()).map(str::to_string))
            .collect();
        let meta =
            json!({ "compacted": true, "dropped": ids.len(), "tool_bodies_dropped": tool_dropped });
        self.workspace()?.db.add_message_at(
            &session,
            "summary",
            &summary,
            Some(&meta),
            created_at,
        )?;
        self.workspace()?.db.delete_messages(&ids)?;
        self.ensure_event_log_intact(&session, events_before)?;
        self.emit(
            "context.compacted",
            None,
            json!({
                "stage": "summary",
                "dropped": ids.len(),
                "tool_bodies_dropped": tool_dropped,
                "kept": msgs.len() - ids.len(),
                "summary_chars": summary.len(),
                "summary": true,
                "budget_chars": CONTEXT_BUDGET_CHARS,
            }),
        )?;
        Ok(())
    }

    fn ensure_event_log_intact(&self, session: &str, before: i64) -> Result<(), (String, String)> {
        let now = self.workspace()?.db.count_events(session)?;
        if now < before {
            return Err((
                "IO".into(),
                "compaction must not delete event-log rows".into(),
            ));
        }
        Ok(())
    }

    pub(crate) fn diagnostics_run(&mut self, params: &Value) -> Result<Value, (String, String)> {
        let root = self.workspace()?.ws.root().to_path_buf();
        if let Some(command) = optional_str(params, "command") {
            self.workspace()?
                .db
                .meta_set("diagnostics_command", &command)?;
        }
        let command = match self.workspace()?.db.meta_get("diagnostics_command")? {
            Some(cmd) if !cmd.trim().is_empty() => cmd,
            _ => default_diagnostics_command(&root)?,
        };
        let ran = run_exec_timed(&root, &command, 30, Some(&self.cancel_flag()))
            .map_err(|e| ("DIAGNOSTICS".into(), e))?;
        if ran
            .get("timed_out")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            let message = "diagnostics command timed out";
            self.raise_error("DIAGNOSTICS", message)?;
            return Err(("DIAGNOSTICS".into(), message.into()));
        }
        let stdout = ran.get("stdout").and_then(|v| v.as_str()).unwrap_or("");
        let stderr = ran.get("stderr").and_then(|v| v.as_str()).unwrap_or("");
        let mut text = String::new();
        text.push_str(stdout);
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(stderr);
        let parsed = diagnostics::parse_diagnostics(&text, &root);
        let rows: Vec<Value> = parsed.iter().map(|d| diag_json(d, &command)).collect();
        self.workspace()?.db.replace_diagnostics(&rows, &command)?;
        let exit_code = ran.get("exit_code").cloned().unwrap_or(Value::Null);
        self.emit(
            "diagnostics.updated",
            None,
            json!({ "count": rows.len(), "command": command, "exit_code": exit_code }),
        )?;
        let failed = exit_code.as_i64().unwrap_or(0) != 0 && rows.is_empty();
        if failed {
            let message = "diagnostics command failed without parseable output";
            self.raise_error("DIAGNOSTICS", message)?;
            return Err(("DIAGNOSTICS".into(), message.into()));
        }
        Ok(json!({
            "command": command,
            "exit_code": exit_code,
            "diagnostics": rows,
        }))
    }

    pub(crate) fn diagnostics_list(&self) -> Result<Value, (String, String)> {
        let rows = self.workspace()?.db.list_diagnostics()?;
        Ok(json!({ "diagnostics": rows }))
    }

    pub(crate) fn raise_error(
        &mut self,
        code: &str,
        message: &str,
    ) -> Result<(), (String, String)> {
        let message = gade_index::redact_secrets(message);
        self.emit(
            "error.raised",
            None,
            json!({
                "code": code,
                "message": message,
                "actions": ["restart", "resume"],
            }),
        )
    }

    pub(crate) fn touch_snapshot(&mut self) {
        let _ = self.session_snapshot();
    }
}

fn proposal_ids(rows: &[Value]) -> Vec<String> {
    rows.iter()
        .filter_map(|row| row.get("id").and_then(|v| v.as_str()).map(str::to_string))
        .collect()
}

fn msg_len(msg: &Value) -> usize {
    msg.get("content")
        .and_then(|v| v.as_str())
        .map(|s| s.len())
        .unwrap_or(0)
}

fn is_tool_body(msg: &Value) -> bool {
    let role = msg.get("role").and_then(|v| v.as_str()).unwrap_or("");
    if role == "tool" {
        return true;
    }
    msg.pointer("/meta/kind").and_then(|v| v.as_str()) == Some("tool_result")
}

fn default_diagnostics_command(root: &Path) -> Result<String, (String, String)> {
    if root.join("Cargo.toml").is_file() {
        return Ok("cargo check --message-format=short --color=never".into());
    }
    Err((
        "NO_DIAGNOSTICS".into(),
        "no diagnostics command configured and no Cargo.toml was found".into(),
    ))
}

fn optional_str(params: &Value, key: &str) -> Option<String> {
    super::optional_str(params, key)
}
