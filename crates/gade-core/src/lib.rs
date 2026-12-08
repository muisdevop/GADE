//! Request dispatch. Deliberately free of transport I/O so it can be tested without a process.

pub mod acp;
pub mod agent;
pub mod db;
mod diagnostics;
pub mod diff;
pub mod export_ts;
pub mod git;
mod local_account;
pub mod ignore_walk;
mod index_api;
mod index_worker;
pub mod memory;
mod policy;
pub mod protocol;
pub mod providers;
pub mod search;
pub mod server;
mod session_api;
pub mod tools;
pub mod watch;
pub mod workspace;

use agent::{
    extract_tool_call, followup_after_tool, is_stub_command, mode_capabilities, mode_rank,
    proposals_from_tool, run_stub, should_follow_up, tool_result_for_prompt, validate_mode,
};
use db::{GlobalDb, WorkspaceDb};
use gade_platform::{atomic_write, content_hash};
use ignore_walk::list_entries;
use protocol::{EventEnvelope, Request, Response, EVENT_SCHEMA};
use search::{replace_in_file, SearchParams, MAX_FILE_BYTES};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tools::{
    action_hash, catalog as tools_catalog, decision_for, run_exec_timed, tool_risk, DIRECT_ACK,
};
use workspace::Workspace;

pub struct OpenedWorkspace {
    pub ws: Workspace,
    pub db: WorkspaceDb,
    pub session_id: String,
    pub project_id: String,
    pub next_seq: u64,
    /// Hashes we just wrote; watcher should ignore matching external events.
    pub self_writes: HashSet<(String, String)>,
    /// Background FTS/symbol indexer. Absent until a workspace is open.
    pub(crate) index: Option<index_worker::IndexHandle>,
}

pub struct State {
    pub global: GlobalDb,
    pub workspace: Option<OpenedWorkspace>,
    /// Events produced by the last dispatch; transport drains them.
    emitted: Vec<EventEnvelope>,
    /// When set, subscribe replay was prepared for the transport.
    pub subscribe_replay: Option<Vec<EventEnvelope>>,
    /// Risk classes allowed for the remainder of the current agent turn (R2/R3).
    turn_allow: HashMap<String, bool>,
    /// Typed acknowledgment that Full access may use the Direct execution tier.
    direct_ack: bool,
    /// Set by `agent.cancel` / `agent.pause`; cleared on the next `agent.send`.
    /// Shared so the pipe reader can interrupt a blocked exec within 1 s.
    cancelled: Arc<AtomicBool>,
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

impl State {
    pub fn new() -> Self {
        let global = GlobalDb::open().expect("open global database");
        Self::with_global(global)
    }

    pub fn with_global(global: GlobalDb) -> Self {
        Self {
            global,
            workspace: None,
            emitted: Vec::new(),
            subscribe_replay: None,
            turn_allow: HashMap::new(),
            direct_ack: false,
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancelled)
    }

    pub fn request_cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn take_emitted(&mut self) -> Vec<EventEnvelope> {
        std::mem::take(&mut self.emitted)
    }

    pub fn take_subscribe_replay(&mut self) -> Option<Vec<EventEnvelope>> {
        self.subscribe_replay.take()
    }

    pub fn dispatch(&mut self, req: Request) -> Response {
        let id = req.id;
        match self.handle(&req.method, req.params) {
            Ok(result) => Response::ok(id, result),
            Err((code, message)) => Response::err(id, &code, message),
        }
    }

    fn handle(&mut self, method: &str, params: Value) -> Result<Value, (String, String)> {
        self.drain_index_notes();
        match method {
            "hello" => Ok(json!({
                "name": "gade-core",
                "version": env!("CARGO_PKG_VERSION"),
                "protocol": protocol::PROTOCOL,
            })),

            "app.paths" => Ok(json!({
                "data_dir": gade_platform::data_dir().to_string_lossy(),
                "workspace": self.workspace.as_ref().map(|w| w.ws.root().to_string_lossy().to_string()),
            })),

            "workspace.open" => {
                let path = required_str(&params, "path")?;
                self.open_workspace(&path, false)
            }

            "workspace.create" => {
                let path = required_str(&params, "path")?;
                self.open_workspace(&path, true)
            }

            "workspace.recent" => {
                let recent = self.global.recent_workspaces(20)?;
                Ok(json!({ "workspaces": recent }))
            }

            "dir.list" => {
                let rel = optional_str(&params, "path").unwrap_or_default();
                let opened = self.workspace()?;
                let excludes = opened.db.excludes()?;
                let entries = list_entries(opened.ws.root(), &rel, &excludes)
                    .map_err(|e| ("IO".to_string(), e))?;
                let entries: Vec<Value> = entries
                    .into_iter()
                    .map(|(name, path, is_dir)| json!({ "name": name, "path": path, "is_dir": is_dir }))
                    .collect();
                Ok(json!({ "entries": entries }))
            }

            "file.read" => {
                let rel = required_str(&params, "path")?;
                let path = self.workspace()?.ws.resolve(&rel)?;
                let meta = std::fs::metadata(&path)
                    .map_err(|e| ("IO".to_string(), format!("read {rel}: {e}")))?;
                if meta.len() >= MAX_FILE_BYTES {
                    return Err((
                        "TOO_LARGE".to_string(),
                        format!(
                            "{rel} is {} bytes; open limit is {MAX_FILE_BYTES}",
                            meta.len()
                        ),
                    ));
                }
                let bytes = std::fs::read(&path)
                    .map_err(|e| ("IO".to_string(), format!("read {rel}: {e}")))?;
                let text = String::from_utf8(bytes)
                    .map_err(|_| ("NOT_UTF8".to_string(), format!("{rel} is not UTF-8")))?;
                let hash = content_hash(text.as_bytes());
                let draft = self.workspace()?.db.load_draft(&rel)?;
                Ok(json!({
                    "path": rel,
                    "content": text,
                    "hash": hash,
                    "draft": draft,
                }))
            }

            "file.write" => self.file_write(params),

            "draft.save" => {
                let rel = required_str(&params, "path")?;
                let content = required_str(&params, "content")?;
                self.workspace()?.db.save_draft(&rel, &content)?;
                Ok(json!({ "path": rel }))
            }

            "draft.clear" => {
                let rel = required_str(&params, "path")?;
                self.workspace()?.db.clear_draft(&rel)?;
                Ok(json!({ "path": rel }))
            }

            "editor.state.save" => {
                let root = self.workspace()?.ws.root().to_string_lossy().to_string();
                self.global.save_editor_state(&root, &params)?;
                Ok(json!({ "ok": true }))
            }

            "editor.state.load" => {
                let root = if let Some(p) = optional_str(&params, "path") {
                    std::fs::canonicalize(&p)
                        .map(|c| c.to_string_lossy().to_string())
                        .unwrap_or(p)
                } else {
                    self.workspace()?.ws.root().to_string_lossy().to_string()
                };
                let state = self.global.load_editor_state(&root)?;
                Ok(json!({ "state": state }))
            }

            "keymap.get" => Ok(json!({ "mode": self.global.keymap()? })),

            "keymap.set" => {
                let mode = required_str(&params, "mode")?;
                if !matches!(mode.as_str(), "default" | "vim" | "emacs") {
                    return Err((
                        "BAD_PARAMS".into(),
                        "mode must be default, vim, or emacs".into(),
                    ));
                }
                self.global.set_keymap(&mode)?;
                Ok(json!({ "mode": mode }))
            }

            "events.subscribe" => {
                let last_seq = params.get("last_seq").and_then(|v| v.as_u64()).unwrap_or(0);
                let opened = self.workspace()?;
                let session = opened.session_id.clone();
                let rows = opened.db.events_after(&session, last_seq)?;
                let replay: Vec<EventEnvelope> = rows
                    .into_iter()
                    .filter_map(EventEnvelope::from_value)
                    .collect();
                self.subscribe_replay = Some(replay);
                Ok(json!({
                    "session": session,
                    "last_seq": last_seq,
                }))
            }

            "search.start" => {
                let query = required_str(&params, "query")?;
                let sp = SearchParams {
                    query,
                    case_sensitive: params
                        .get("case_sensitive")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    whole_word: params
                        .get("whole_word")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    is_regex: params
                        .get("regex")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false),
                    include: optional_str(&params, "include"),
                    exclude: optional_str(&params, "exclude"),
                };
                let (root, excludes) = {
                    let opened = self.workspace()?;
                    (opened.ws.root().to_path_buf(), opened.db.excludes()?)
                };
                let search_id = ulid::Ulid::new().to_string();
                let mut hits_for_emit = Vec::new();
                let hit_count = search::run_search(&root, &excludes, &sp, |hit| {
                    hits_for_emit.push(hit);
                })
                .map_err(|e| ("BAD_PARAMS".to_string(), e))?;
                for hit in hits_for_emit {
                    self.emit(
                        "search.hit",
                        None,
                        json!({
                            "search_id": search_id,
                            "path": hit.path,
                            "line": hit.line,
                            "column": hit.column,
                            "preview": hit.preview,
                        }),
                    )?;
                }
                self.emit(
                    "search.completed",
                    None,
                    json!({ "search_id": search_id, "hits": hit_count }),
                )?;
                Ok(json!({ "search_id": search_id, "hits": hit_count }))
            }

            "search.replace" => self.search_replace(params),

            "mode.get" => {
                let mode = self.workspace()?.db.mode()?;
                Ok(mode_capabilities(&mode))
            }

            "mode.set" => {
                let next = required_str(&params, "mode")?;
                if !validate_mode(&next) {
                    return Err((
                        "BAD_PARAMS".into(),
                        "mode must be chat|review|semi|full".into(),
                    ));
                }
                let current = self.workspace()?.db.mode()?;
                let confirmed = params
                    .get("confirm")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if mode_rank(&next) > mode_rank(&current) && !confirmed {
                    return Err((
                        "CONFIRM_REQUIRED".into(),
                        format!("switching from {current} to {next} requires confirm: true"),
                    ));
                }
                if next == "full" {
                    let ack = optional_str(&params, "direct_ack").unwrap_or_default();
                    if ack != DIRECT_ACK && !self.direct_ack {
                        return Err((
                            "DIRECT_ACK_REQUIRED".into(),
                            format!(
                                "entering Full access on Direct tier requires direct_ack: \"{DIRECT_ACK}\""
                            ),
                        ));
                    }
                    self.direct_ack = true;
                }
                self.workspace()?.db.set_mode(&next)?;
                self.emit(
                    "mode.changed",
                    None,
                    json!({ "from": current, "to": next, "exec_tier": "direct" }),
                )?;
                self.touch_snapshot();
                Ok(mode_capabilities(&next))
            }

            "tools.list" => Ok(json!({ "tools": tools_catalog(), "exec_tier": "direct" })),

            "tool.call" => self.tool_call(params),

            "approval.list" => {
                let status = optional_str(&params, "status");
                let list = self.workspace()?.db.list_approvals(status.as_deref())?;
                Ok(json!({ "approvals": list }))
            }

            "approval.resolve" => self.approval_resolve(params),

            "exec.tier" => Ok(json!({
                "tier": "direct",
                "default_tier": "direct",
                "sandboxed_available": gade_platform::sandbox::available(),
                "sandboxed_status": gade_platform::sandbox::STATUS_CODE,
                "enforced": gade_platform::sandbox::capability(),
                "note": gade_platform::sandbox::STATUS,
                "direct_ack": self.direct_ack,
                "timeout_secs": tools::EXEC_TIMEOUT_SECS,
                "output_ceiling": tools::EXEC_OUTPUT_CEILING,
            })),

            "git.status" => {
                let root = self.workspace()?.ws.root().to_path_buf();
                git::status(&root).map_err(|e| ("GIT".into(), e))
            }
            "git.diff" => {
                let staged = params
                    .get("staged")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let root = self.workspace()?.ws.root().to_path_buf();
                git::diff(&root, staged).map_err(|e| ("GIT".into(), e))
            }
            "git.log" => {
                let limit = params.get("limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize;
                let root = self.workspace()?.ws.root().to_path_buf();
                git::log(&root, limit).map_err(|e| ("GIT".into(), e))
            }
            "git.branch" => {
                let root = self.workspace()?.ws.root().to_path_buf();
                git::branch(&root).map_err(|e| ("GIT".into(), e))
            }
            "git.fetch" => {
                let root = self.workspace()?.ws.root().to_path_buf();
                self.git_call(git::fetch(&root))
            }
            "git.pull" => {
                let root = self.workspace()?.ws.root().to_path_buf();
                self.git_call(git::pull(&root))
            }
            "git.push" => {
                let root = self.workspace()?.ws.root().to_path_buf();
                self.git_call(git::push(&root))
            }
            "git.blame" => {
                let path = required_str(&params, "path")?;
                let root = self.workspace()?.ws.root().to_path_buf();
                self.git_call(git::blame(&root, &path))
            }
            "git.stage" => {
                let paths: Vec<String> = params
                    .get("paths")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();
                let (root, session) = {
                    let opened = self.workspace()?;
                    (opened.ws.root().to_path_buf(), opened.session_id.clone())
                };
                let out = git::stage(&root, &paths).map_err(|e| ("GIT".into(), e))?;
                self.audit(
                    "git.stage",
                    Some(&session),
                    &format!("staged {} path(s)", paths.len()),
                    &json!({ "paths": paths }),
                )?;
                Ok(out)
            }
            "git.commit" => {
                let message = required_str(&params, "message")?;
                let (root, session) = {
                    let opened = self.workspace()?;
                    (opened.ws.root().to_path_buf(), opened.session_id.clone())
                };
                let out = git::commit(&root, &message).map_err(|e| ("GIT".into(), e))?;
                self.audit(
                    "git.commit",
                    Some(&session),
                    "commit",
                    &json!({ "message": message }),
                )?;
                Ok(out)
            }
            "git.worktree.list" => {
                let root = self.workspace()?.ws.root().to_path_buf();
                git::worktree_list(&root).map_err(|e| ("GIT".into(), e))
            }
            "git.worktree.add" => {
                let name = required_str(&params, "name")?;
                let root = self.workspace()?.ws.root().to_path_buf();
                let out = git::worktree_add(&root, &name).map_err(|e| ("GIT".into(), e))?;
                let session = self.workspace()?.session_id.clone();
                self.audit(
                    "git.worktree.add",
                    Some(&session),
                    "worktree add",
                    &json!({ "name": name, "path": out.get("path") }),
                )?;
                Ok(out)
            }
            "git.worktree.remove" => {
                let path = required_str(&params, "path")?;
                let root = self.workspace()?.ws.root().to_path_buf();
                let force = params
                    .get("force")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                git::worktree_remove(&root, &path, force).map_err(|e| ("GIT".into(), e))
            }
            "acp.hello" | "acp.handshake" => Ok(acp::handshake(&params)),
            "acp.session" => {
                let opened = self.workspace()?;
                let session = opened.session_id.clone();
                let project = opened.project_id.clone();
                let worktree = opened.db.session_worktree(&session)?;
                Ok(acp::session_view(
                    &session,
                    &project,
                    worktree.as_deref(),
                ))
            }

            "memory.get" => {
                let topic = optional_str(&params, "topic");
                let root = self.workspace()?.ws.root().to_path_buf();
                memory::get(&root, topic.as_deref()).map_err(|e| ("MEMORY".into(), e))
            }
            "memory.set" => {
                let topic = optional_str(&params, "topic");
                let content = required_str(&params, "content")?;
                let (root, session) = {
                    let opened = self.workspace()?;
                    (opened.ws.root().to_path_buf(), opened.session_id.clone())
                };
                let out = memory::set(&root, topic.as_deref(), &content)
                    .map_err(|e| ("MEMORY".into(), e))?;
                self.audit(
                    "memory.set",
                    Some(&session),
                    "memory write",
                    &json!({ "topic": topic, "bytes": content.len() }),
                )?;
                Ok(out)
            }

            "secrets.set" => {
                let name = required_str(&params, "name")?;
                let value = required_str(&params, "value")?;
                reject_stored_api_key(&value)?;
                gade_platform::secrets::set(&name, &value).map_err(|e| ("SECRETS".into(), e))?;
                self.global.secret_index_add(&name)?;
                self.audit(
                    "secrets.set",
                    None,
                    &format!("secret set: {name}"),
                    &json!({ "name": name }),
                )?;
                Ok(json!({ "name": name, "stored": true }))
            }
            "secrets.get" => {
                // Never return the value to the UI — only existence.
                let name = required_str(&params, "name")?;
                let present = gade_platform::secrets::get(&name)
                    .map_err(|e| ("SECRETS".into(), e))?
                    .is_some();
                Ok(json!({ "name": name, "present": present }))
            }
            "secrets.list" => {
                let names = self.global.secret_names()?;
                let metas = gade_platform::secrets::list_names(&names);
                Ok(json!({
                    "secrets": metas.iter().map(|m| json!({ "name": m.name })).collect::<Vec<_>>(),
                }))
            }
            "secrets.delete" => {
                let name = required_str(&params, "name")?;
                let deleted =
                    gade_platform::secrets::delete(&name).map_err(|e| ("SECRETS".into(), e))?;
                self.global.secret_index_remove(&name)?;
                self.audit(
                    "secrets.delete",
                    None,
                    &format!("secret deleted: {name}"),
                    &json!({ "name": name }),
                )?;
                Ok(json!({ "name": name, "deleted": deleted }))
            }

            "providers.list" => Ok(json!({
                "builtins": providers::builtins(),
                "configured": self.global.list_provider_configs()?,
                "default": self.global.default_provider()?,
            })),
            "providers.key_status" => self.provider_key_status(&params),
            "providers.set_default" => {
                let id = required_str(&params, "id")?;
                if self.global.get_provider_config(&id)?.is_none() {
                    return Err(("NO_PROVIDER".into(), format!("unknown provider {id}")));
                }
                self.global.set_default_provider(&id)?;
                Ok(json!({ "default": id }))
            }
            "providers.configure" => {
                let id = required_str(&params, "id")?;
                let family = required_str(&params, "family")?;
                let endpoint = required_str(&params, "endpoint")?;
                let model = required_str(&params, "model")?;
                providers::validate_custom(&endpoint, &family)
                    .map_err(|e| ("BAD_PARAMS".into(), e))?;
                let secret_name = optional_str(&params, "secret_name")
                    .unwrap_or_else(|| format!("provider-{id}"));
                if let Some(key) = optional_str(&params, "api_key") {
                    let key = reject_new_api_key(&key)?;
                    gade_platform::secrets::set(&secret_name, key)
                        .map_err(|e| ("SECRETS".into(), e))?;
                    self.global.secret_index_add(&secret_name)?;
                }
                let cfg = json!({
                    "family": family,
                    "endpoint": endpoint,
                    "model": model,
                    "secret_name": secret_name,
                });
                self.global.set_provider_config(&id, &cfg)?;
                self.audit(
                    "providers.configure",
                    None,
                    &format!("configured provider {id}"),
                    &json!({ "id": id, "family": family, "endpoint": endpoint, "model": model }),
                )?;
                Ok(json!({ "id": id, "configured": true }))
            }
            "providers.build_request" => {
                let family = required_str(&params, "family")?;
                let model = required_str(&params, "model")?;
                let text = required_str(&params, "text")?;
                let body = providers::build_chat_request(&family, &model, &text)
                    .map_err(|e| ("BAD_PARAMS".into(), e))?;
                Ok(json!({ "family": family, "body": body }))
            }
            "providers.chat" => {
                let id = required_str(&params, "id")?;
                let text = required_str(&params, "text")?;
                let cfg = self
                    .global
                    .get_provider_config(&id)?
                    .ok_or(("NO_PROVIDER".into(), format!("unknown provider {id}")))?;
                let family = cfg["family"].as_str().unwrap_or("").to_string();
                let endpoint = cfg["endpoint"].as_str().unwrap_or("").to_string();
                let stored_model = cfg["model"].as_str().unwrap_or("");
                let model = providers::canonical_chat_model(&endpoint, stored_model);
                let secret_name = cfg["secret_name"].as_str().unwrap_or("").to_string();
                let local = endpoint.starts_with("http://127.0.0.1")
                    || endpoint.starts_with("http://localhost");
                let api_key = match gade_platform::secrets::get(&secret_name) {
                    Ok(Some(key)) => key,
                    Ok(None) if local => String::new(),
                    Ok(None) => {
                        return Err(("NO_SECRET".into(), format!("secret {secret_name} not set")))
                    }
                    Err(e) => return Err(("SECRETS".into(), e)),
                };
                // A previous failed save may have stored fault text. Refuse it before HTTP
                // so it is never placed on Authorization or x-api-key.
                reject_stored_api_key(&api_key)?;
                let session = self.workspace.as_ref().map(|w| w.session_id.clone());
                // Collect deltas first (emit after key is dropped to avoid holding secrets across I/O events).
                let mut deltas: Vec<String> = Vec::new();
                let result = {
                    let mut on_delta = |d: &str| {
                        deltas.push(d.to_string());
                    };
                    let r = providers::chat_streaming(
                        &family,
                        &endpoint,
                        &model,
                        &api_key,
                        &text,
                        &mut on_delta,
                    )
                    .map_err(|e| ("PROVIDER".into(), e))?;
                    drop(api_key);
                    r
                };
                for d in &deltas {
                    self.emit(
                        "agent.thinking",
                        None,
                        json!({ "delta": d, "provider": id }),
                    )?;
                }
                self.audit(
                    "providers.chat",
                    session.as_deref(),
                    &format!("chat via {id}"),
                    &json!({
                        "id": id,
                        "family": family,
                        "model": model,
                        "latency_ms": result.latency_ms,
                        "input_tokens": result.input_tokens,
                        "output_tokens": result.output_tokens,
                        "streamed": !deltas.is_empty(),
                    }),
                )?;
                Ok(json!({
                    "text": result.text,
                    "latency_ms": result.latency_ms,
                    "input_tokens": result.input_tokens,
                    "output_tokens": result.output_tokens,
                    "streamed": result.streamed,
                }))
            }

            "audit.list" => {
                let limit = params.get("limit").and_then(|v| v.as_u64()).unwrap_or(100) as usize;
                Ok(json!({ "entries": self.global.list_audit(limit)? }))
            }

            "terminal.run" => {
                let command = required_str(&params, "command")?;
                if let Some(reason) = policy::denied_command(&command) {
                    return Err(("DENIED".into(), reason));
                }
                let mode = self.workspace()?.db.mode()?;
                if mode == "chat" {
                    return Err(("DENIED".into(), "terminal.run denied in chat mode".into()));
                }
                if matches!(mode.as_str(), "review" | "semi") {
                    // Route through approval policy as R2 exec.
                    let session = self.workspace()?.session_id.clone();
                    let tier = params
                        .get("tier")
                        .and_then(|v| v.as_str())
                        .unwrap_or("direct");
                    match self.invoke_tool(
                        &mode,
                        &session,
                        "exec",
                        json!({ "command": command, "tier": tier }),
                    )? {
                        ToolOutcome::Ran(v) => Ok(v),
                        ToolOutcome::Pending(a) => Ok(json!({ "pending_approval": a })),
                        ToolOutcome::Denied(reason) => Err(("DENIED".into(), reason)),
                    }
                } else {
                    let root = self.resolve_exec_dir(optional_str(&params, "worktree").as_deref(), None)?;
                    let session = self.workspace()?.session_id.clone();
                    let tier = params
                        .get("tier")
                        .and_then(|v| v.as_str())
                        .unwrap_or("direct");
                    let sandboxed = tier == "sandboxed";
                    self.emit(
                        "execution.started",
                        None,
                        json!({ "command": command, "tier": if sandboxed { "sandboxed" } else { "direct" } }),
                    )?;
                    let use_pty = !sandboxed
                        && params.get("pty").and_then(|v| v.as_bool()).unwrap_or(true);
                    let timeout_secs = params
                        .get("timeout_secs")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(tools::EXEC_TIMEOUT_SECS);
                    let cancel = Arc::clone(&self.cancelled);
                    let out = if sandboxed {
                        let _ = git::ensure_exclude(&root, ".gade/sandbox/");
                        gade_platform::sandbox::run(&root, &command, timeout_secs, Some(&cancel))
                            .map_err(|e| ("EXEC".into(), e))?
                    } else if use_pty {
                        gade_platform::pty::run_command(&root, &command)
                            .map_err(|e| ("EXEC".into(), e))?
                    } else {
                        run_exec_timed(&root, &command, timeout_secs, Some(&cancel))
                            .map_err(|e| ("EXEC".into(), e))?
                    };
                    self.emit(
                        "execution.exited",
                        None,
                        json!({
                            "exit_code": out.get("exit_code"),
                            "timed_out": out.get("timed_out"),
                            "tier": out.get("tier").and_then(|v| v.as_str()).unwrap_or(if sandboxed { "sandboxed" } else { "direct" }),
                            "pty": out.get("pty").and_then(|v| v.as_bool()).unwrap_or(false),
                        }),
                    )?;
                    self.audit(
                        "terminal.run",
                        Some(&session),
                        "terminal command",
                        &json!({ "command": command, "tier": if sandboxed { "sandboxed" } else { "direct" }, "pty": use_pty }),
                    )?;
                    Ok(out)
                }
            }

            "agent.history" => {
                let session = self.workspace()?.session_id.clone();
                let messages = self.workspace()?.db.list_messages(&session, 200)?;
                Ok(json!({ "messages": messages }))
            }

            "agent.send" => self.agent_send(params),

            "computer.screenshot" | "computer.click" | "computer.type" | "computer.key" => {
                let mode = self.workspace()?.db.mode()?;
                let session = self.workspace()?.session_id.clone();
                let name = match method {
                    "computer.screenshot" => "computer_screenshot",
                    "computer.click" => "computer_click",
                    "computer.type" => "computer_type",
                    "computer.key" => "computer_key",
                    _ => unreachable!(),
                };
                match self.invoke_tool(&mode, &session, name, params)? {
                    ToolOutcome::Ran(v) => Ok(v),
                    ToolOutcome::Pending(a) => Ok(json!({ "pending_approval": a })),
                    ToolOutcome::Denied(reason) => Err(("DENIED".into(), reason)),
                }
            }

            "agent.cancel" => {
                self.cancelled.store(true, Ordering::SeqCst);
                self.turn_allow.clear();
                let session = self.workspace.as_ref().map(|w| w.session_id.clone());
                self.emit("agent.cancelled", None, json!({ "reason": "user" }))?;
                self.audit(
                    "agent.cancel",
                    session.as_deref(),
                    "agent cancelled",
                    &json!({}),
                )?;
                Ok(json!({ "cancelled": true }))
            }

            "proposal.list" => {
                let status = optional_str(&params, "status");
                let list = self.workspace()?.db.list_proposals(status.as_deref())?;
                Ok(json!({ "proposals": list }))
            }

            "proposal.accept" => self.proposal_accept(params),

            "proposal.reject" => {
                let id = required_str(&params, "id")?;
                let comment = optional_str(&params, "comment").unwrap_or_default();
                let prop = self
                    .workspace()?
                    .db
                    .get_proposal(&id)?
                    .ok_or(("NO_PROPOSAL".into(), format!("unknown proposal {id}")))?;
                if prop["status"].as_str() != Some("pending") {
                    return Err(("BAD_STATE".into(), "proposal is not pending".into()));
                }
                self.workspace()?.db.set_proposal_status(&id, "rejected")?;
                self.emit(
                    "proposal.rejected",
                    None,
                    json!({ "id": id, "comment": comment }),
                )?;
                Ok(json!({ "id": id, "status": "rejected" }))
            }

            "proposal.hunks" => {
                let id = required_str(&params, "id")?;
                let prop = self
                    .workspace()?
                    .db
                    .get_proposal(&id)?
                    .ok_or(("NO_PROPOSAL".into(), format!("unknown proposal {id}")))?;
                let path = prop["path"].as_str().unwrap().to_string();
                let content = prop["content"].as_str().unwrap().to_string();
                let base_hash = prop["base_hash"].as_str().unwrap().to_string();
                let disk = self.workspace()?.ws.resolve(&path)?;
                let before = std::fs::read_to_string(&disk).unwrap_or_default();
                if content_hash(before.as_bytes()) != base_hash {
                    return Err((
                        "CONFLICT".into(),
                        format!("{path} changed since proposal was created"),
                    ));
                }
                Ok(json!({
                    "id": id,
                    "path": path,
                    "hunks": diff::hunks_json(&before, &content),
                }))
            }

            "proposal.accept_hunk" => self.proposal_accept_hunk(params),

            "proposal.reject_hunk" => self.proposal_reject_hunk(params),

            "agent.pause" => {
                // Pause stops further tool effects; in-flight exec watches the flag.
                let t0 = std::time::Instant::now();
                self.cancelled.store(true, Ordering::SeqCst);
                self.turn_allow.clear();
                let session = self.workspace.as_ref().map(|w| w.session_id.clone());
                self.emit("agent.paused", None, json!({ "reason": "user" }))?;
                self.audit(
                    "agent.pause",
                    session.as_deref(),
                    "agent paused",
                    &json!({}),
                )?;
                Ok(json!({
                    "paused": true,
                    "within_ms": t0.elapsed().as_millis(),
                }))
            }

            "lease.status" => {
                let opened = self.workspace()?;
                Ok(json!({
                    "session": opened.session_id,
                    "lease": opened.db.write_lease()?,
                }))
            }

            "session.revert" => self.session_revert(None, &params),

            "file.revert" => {
                let path = required_str(&params, "path")?;
                self.session_revert(Some(path), &params)
            }

            "session.create" => {
                let kind = optional_str(&params, "kind").unwrap_or_else(|| "agent".into());
                let worktree = optional_str(&params, "worktree");
                let bound = if let Some(path) = worktree.as_deref() {
                    Some(self.checked_worktree(path)?)
                } else {
                    None
                };
                let id = self.workspace()?.db.create_session(&kind)?;
                if let Some(path) = bound.as_ref() {
                    self.workspace()?
                        .db
                        .set_session_worktree(&id, &path.to_string_lossy())?;
                }
                let lease = self.workspace()?.db.write_lease()?;
                Ok(json!({
                    "session": id,
                    "lease": lease,
                    "can_write": lease.as_deref() == Some(id.as_str()),
                    "worktree": bound,
                }))
            }

            "session.bind" => {
                let id = required_str(&params, "session")?;
                let path = self.checked_worktree(&required_str(&params, "worktree")?)?;
                self.workspace()?
                    .db
                    .set_session_worktree(&id, &path.to_string_lossy())?;
                Ok(json!({
                    "session": id,
                    "worktree": path,
                    "can_write": false,
                }))
            }

            "journal.list" => {
                let session = self.workspace()?.session_id.clone();
                let entries = self.workspace()?.db.list_journal_summary(&session)?;
                Ok(json!({ "entries": entries }))
            }

            "index.status" => self.index_status(),
            "index.rebuild" => self.index_rebuild(),
            "index.symbols" => self.index_symbols_rpc(&params),
            "index.definition" => self.index_definition(&params),
            "index.references" => self.index_references(&params),
            "index.retrieve" => self.index_retrieve(&params),
            "index.wait" => self.index_wait(&params),

            "session.snapshot" => self.session_snapshot(),
            "session.restore" => self.session_restore(),

            "context.compact" => {
                self.compact_context()?;
                let session = self.workspace()?.session_id.clone();
                let messages = self.workspace()?.db.list_messages(&session, 500)?;
                Ok(json!({ "ok": true, "messages": messages.len() }))
            }

            "rewards.status" => {
                let session = self.workspace()?.session_id.clone();
                let messages = self.workspace()?.db.list_messages(&session, 500)?;
                let turns = messages
                    .iter()
                    .filter(|m| m.get("role").and_then(|v| v.as_str()) == Some("user"))
                    .count();
                Ok(json!({
                    "points": local_account::points_for(turns),
                    "turns": turns,
                }))
            }

            "invite.create" => {
                let root = self.workspace()?.ws.root().to_path_buf();
                let nonce = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as u64)
                    .unwrap_or(0);
                local_account::create_invite(&root, nonce).map_err(|e| ("IO".into(), e))
            }

            "invite.list" => {
                let root = self.workspace()?.ws.root().to_path_buf();
                local_account::list_invites(&root).map_err(|e| ("IO".into(), e))
            }

            "diagnostics.run" => self.diagnostics_run(&params),
            "diagnostics.list" => self.diagnostics_list(),

            other => Err(("NO_METHOD".to_string(), format!("unknown method: {other}"))),
        }
    }

    fn open_workspace(&mut self, path: &str, create: bool) -> Result<Value, (String, String)> {
        if self
            .workspace
            .as_ref()
            .is_some_and(|opened| same_workspace_root(opened.ws.root(), path))
        {
            return self.opened_view();
        }
        // Drop the previous indexer before opening a different root on this process.
        self.workspace = None;
        let ws = if create {
            Workspace::create(path)?
        } else {
            Workspace::open(path)?
        };
        // Only after writability succeeds do we create the workspace DB.
        let root = ws.root().to_string_lossy().to_string();
        let db = WorkspaceDb::open_for_root(&root)?;
        let (session_id, next_seq) = db.ensure_editor_session()?;
        resolve_pending_journal(&ws, &db)?;
        self.global.touch_recent(&root)?;
        let project_id = db.root_hash.clone();
        match db.write_lease()? {
            Some(existing) if existing != session_id => {}
            _ => db.set_write_lease(&session_id)?,
        }
        self.workspace = Some(OpenedWorkspace {
            ws,
            db,
            session_id: session_id.clone(),
            project_id: project_id.clone(),
            next_seq,
            self_writes: HashSet::new(),
            index: None,
        });
        let excludes = self.workspace.as_ref().unwrap().db.excludes()?;
        let entries = list_entries(self.workspace.as_ref().unwrap().ws.root(), "", &excludes)
            .map_err(|e| ("IO".to_string(), e))?;
        let entries: Vec<Value> = entries
            .into_iter()
            .map(|(name, path, is_dir)| json!({ "name": name, "path": path, "is_dir": is_dir }))
            .collect();
        self.emit(
            "workspace.opened",
            None,
            json!({ "root": root, "session": session_id }),
        )?;
        let snapshot = self
            .snapshot_summary()
            .unwrap_or_else(|_| json!({ "available": false }));
        // FR-INDEX-006: the Opened payload is complete. Indexing starts after that
        // so this call does not wait on reconcile or the indexer's SQLite writes.
        self.start_index_worker();
        Ok(json!({
            "root": root,
            "entries": entries,
            "session": session_id,
            "project": project_id,
            "index": "background",
            "snapshot": snapshot,
        }))
    }

    /// Second window on the same core: same session, no second indexer.
    fn opened_view(&mut self) -> Result<Value, (String, String)> {
        let needs_index = self
            .workspace
            .as_ref()
            .and_then(|opened| opened.index.as_ref())
            .is_none();
        let root = self.workspace()?.ws.root().to_string_lossy().to_string();
        let session_id = self.workspace()?.session_id.clone();
        let project_id = self.workspace()?.project_id.clone();
        let excludes = self.workspace()?.db.excludes()?;
        let entries = list_entries(self.workspace()?.ws.root(), "", &excludes)
            .map_err(|e| ("IO".to_string(), e))?;
        let entries: Vec<Value> = entries
            .into_iter()
            .map(|(name, path, is_dir)| json!({ "name": name, "path": path, "is_dir": is_dir }))
            .collect();
        let snapshot = self
            .snapshot_summary()
            .unwrap_or_else(|_| json!({ "available": false }));
        if needs_index {
            self.start_index_worker();
        }
        Ok(json!({
            "root": root,
            "entries": entries,
            "session": session_id,
            "project": project_id,
            "index": "background",
            "snapshot": snapshot,
            "attached": true,
        }))
    }

    fn file_write(&mut self, params: Value) -> Result<Value, (String, String)> {
        let rel = required_str(&params, "path")?;
        let content = required_str(&params, "content")?;
        let expected = optional_str(&params, "expected_hash");
        let idem = optional_str(&params, "idem");

        if let Some(ref key) = idem {
            if let Some(row) = self.workspace()?.db.find_journal_by_idem(key)? {
                if let Some(result_json) = row.result_json {
                    let result: Value = serde_json::from_str(&result_json)
                        .map_err(|e| ("IO".to_string(), e.to_string()))?;
                    return Ok(result);
                }
            }
        }

        let path = self.workspace()?.ws.resolve(&rel)?;
        let before_bytes = std::fs::read(&path).unwrap_or_default();
        let before_hash = content_hash(&before_bytes);

        if let Some(expected) = expected {
            if before_hash != expected {
                return Err((
                    "CONFLICT".to_string(),
                    format!("{rel} changed on disk since it was opened (current={before_hash})"),
                ));
            }
        }

        let after_hash = content_hash(content.as_bytes());
        let journal_id = ulid::Ulid::new().to_string();
        let (session, actor) = {
            let opened = self.workspace()?;
            let actor = if idem
                .as_deref()
                .is_some_and(|k| k.starts_with("agent-") || k.starts_with("proposal-accept:"))
            {
                "agent"
            } else {
                "user"
            };
            (opened.session_id.clone(), actor.to_string())
        };
        let as_session = optional_str(&params, "session");
        let writer = as_session.clone().unwrap_or_else(|| session.clone());
        if actor == "agent" || as_session.is_some() {
            if let Some(reason) = policy::denied_secret_path(&rel) {
                return Err(("DENIED".into(), reason));
            }
            match self.workspace()?.db.write_lease()? {
                Some(lease) if lease == writer => {}
                Some(lease) => {
                    return Err((
                        "NO_LEASE".into(),
                        format!(
                            "write lease held by session {lease}; session {writer} cannot write"
                        ),
                    ));
                }
                None => {
                    return Err((
                        "NO_LEASE".into(),
                        format!("no write lease; session {writer} cannot write"),
                    ));
                }
            }
        }
        self.workspace()?.db.insert_journal_pending(
            &journal_id,
            &rel,
            &before_bytes,
            &before_hash,
            &after_hash,
            idem.as_deref(),
            Some(&session),
            &actor,
        )?;

        atomic_write(&path, content.as_bytes())
            .map_err(|e| ("IO".to_string(), format!("write {rel}: {e}")))?;

        let mut result = json!({
            "path": rel,
            "hash": after_hash,
            "bytes": content.len(),
        });
        if actor == "agent" {
            let diags = gade_index::syntax_diagnostics(&rel, &content);
            if !diags.is_empty() {
                result["diagnostics"] = Value::Array(diags);
                result["diagnostics_source"] = json!("tree-sitter");
            }
        }
        self.workspace()?
            .db
            .mark_journal_applied(&journal_id, &result)?;
        let _ = self.workspace()?.db.clear_draft(&rel);
        if let Some(opened) = self.workspace.as_mut() {
            opened.self_writes.insert((rel.clone(), after_hash.clone()));
        }
        self.emit(
            "file.changed",
            idem.clone(),
            json!({ "path": rel, "hash": after_hash, "actor": "user" }),
        )?;
        self.enqueue_reindex(&rel);
        Ok(result)
    }

    fn store_proposals(
        &mut self,
        session: &str,
        mode: &str,
        drafts: Vec<agent::ProposalDraft>,
    ) -> Result<(String, Vec<Value>, Vec<Value>), (String, String)> {
        let mut note = String::new();
        let mut created = Vec::new();
        let mut links = Vec::new();
        let blocked: Vec<String> = drafts
            .iter()
            .filter_map(|draft| {
                policy::denied_secret_path(&draft.path)
                    .map(|reason| format!("{} ({reason})", draft.path))
            })
            .collect();
        if !blocked.is_empty() {
            let reason = format!(
                "denied; nothing in this batch was written or proposed: {}",
                blocked.join("; ")
            );
            return Ok((format!("\n{reason}"), created, vec![json!({ "kind": "denied", "reason": reason })]));
        }
        for draft in drafts {
            let diags = gade_index::syntax_diagnostics(&draft.path, &draft.content);
            note.push_str(&diag_note(&diags));
            if matches!(mode, "semi" | "full") {
                let path = self.workspace()?.ws.resolve(&draft.path)?;
                let before = std::fs::read(&path).unwrap_or_default();
                let base_hash = content_hash(&before);
                let write = self.file_write(json!({
                    "path": draft.path,
                    "content": draft.content,
                    "expected_hash": base_hash,
                    "idem": format!("agent-write:{}:{}", draft.path, ulid::Ulid::new()),
                }))?;
                created.push(json!({
                    "id": write.get("hash"),
                    "path": draft.path,
                    "applied": true,
                    "write": write,
                }));
                links.push(json!({ "kind": "file", "path": draft.path, "applied": true }));
                continue;
            }
            let path = self.workspace()?.ws.resolve(&draft.path)?;
            let before = std::fs::read(&path).unwrap_or_default();
            let base_hash = content_hash(&before);
            let id = ulid::Ulid::new().to_string();
            self.workspace()?.db.insert_proposal(
                &id,
                session,
                &draft.path,
                &base_hash,
                &draft.content,
            )?;
            self.emit(
                "proposal.created",
                None,
                json!({ "id": id, "path": draft.path, "base_hash": base_hash }),
            )?;
            created.push(json!({ "id": id, "path": draft.path, "applied": false }));
            links.push(json!({ "kind": "proposal", "id": id, "path": draft.path }));
        }
        Ok((note, created, links))
    }

    fn agent_send(&mut self, params: Value) -> Result<Value, (String, String)> {
        let text = required_str(&params, "text")?;
        let worktree_hint = optional_str(&params, "worktree");
        let session_hint = optional_str(&params, "session");
        let exec_at = if worktree_hint.is_some() || session_hint.is_some() {
            Some(self.resolve_exec_dir(worktree_hint.as_deref(), session_hint.as_deref())?)
        } else {
            None
        };
        self.cancelled.store(false, Ordering::SeqCst);
        self.turn_allow.clear();
        let (mode, root, excludes, session) = {
            let opened = self.workspace()?;
            (
                opened.db.mode()?,
                opened.ws.root().to_path_buf(),
                opened.db.excludes()?,
                opened.session_id.clone(),
            )
        };
        self.workspace()?
            .db
            .add_message(&session, "user", &text, None)?;
        self.compact_context()?;

        let provider_id = optional_str(&params, "provider")
            .or_else(|| self.global.default_provider().ok().flatten());

        // Live model path for free-form prompts when a provider is configured.
        if !is_stub_command(&text) {
            if let Some(pid) = provider_id {
                let (extra, cites) = self.retrieval_context(&text);
                let mut prompt = text.clone();
                if !extra.is_empty() {
                    prompt.push_str(&extra);
                }
                let mut reply = String::new();
                let mut links = cites.clone();
                let mut created = Vec::new();
                let mut approval = None;
                let mut tool_result = None;
                let mut latency_ms: u64 = 0;
                let mut input_tokens: u64 = 0;
                let mut output_tokens: u64 = 0;
                let mut streamed = false;
                let mut followups = 0u32;
                loop {
                    if self.cancelled.load(Ordering::SeqCst) {
                        reply.push_str("\n\nStopped.");
                        break;
                    }
                    let chat = self.handle("providers.chat", json!({ "id": pid, "text": prompt }))?;
                    latency_ms += chat.get("latency_ms").and_then(|v| v.as_u64()).unwrap_or(0);
                    input_tokens += chat.get("input_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
                    output_tokens += chat.get("output_tokens").and_then(|v| v.as_u64()).unwrap_or(0);
                    streamed = streamed || chat.get("streamed").and_then(|v| v.as_bool()).unwrap_or(false);
                    let piece = chat
                        .get("text")
                        .and_then(|t| t.as_str())
                        .unwrap_or("(empty provider reply)")
                        .to_string();
                    if !reply.is_empty() {
                        reply.push_str("\n\n");
                    }
                    reply.push_str(&piece);
                    let Some(tool) = extract_tool_call(&piece) else {
                        break;
                    };
                    if tool.name == "propose" || tool.name == "propose_edit" {
                        match proposals_from_tool(&tool) {
                            Ok(drafts) if mode != "chat" => {
                                let (note, made, extra_links) =
                                    self.store_proposals(&session, &mode, drafts)?;
                                reply.push_str(&note);
                                created.extend(made);
                                links.extend(extra_links);
                            }
                            Ok(_) => reply.push_str("\nChat mode cannot propose edits. Switch to Review."),
                            Err(err) => reply.push_str(&format!("\n{err}")),
                        }
                        break;
                    }
                    let outcome = match self.invoke_tool(&mode, &session, &tool.name, tool.args.clone())? {
                        ToolOutcome::Ran(v) => {
                            let _ = self.record_tool_body(&session, &tool.name, &v);
                            reply.push_str(&format!("\n\nTool {} finished.", tool.name));
                            links.push(json!({ "kind": "tool", "tool": tool.name }));
                            tool_result = Some(v);
                            "ran"
                        }
                        ToolOutcome::Pending(a) => {
                            reply.push_str(&format!("\n\nWaiting for approval · {}.", tool.name));
                            links.push(json!({ "kind": "approval", "id": a.get("id"), "tool": tool.name }));
                            approval = Some(a);
                            "pending"
                        }
                        ToolOutcome::Denied(reason) => {
                            reply.push_str(&format!("\n\nDenied: {reason}"));
                            links.push(json!({ "kind": "denied", "tool": tool.name, "reason": reason }));
                            tool_result = Some(json!({ "denied": true, "reason": reason }));
                            "denied"
                        }
                    };
                    if !should_follow_up(outcome, followups) {
                        break;
                    }
                    let result = tool_result.as_ref().map(tool_result_for_prompt).unwrap_or_default();
                    followups += 1;
                    prompt = followup_after_tool(&text, &tool.name, &result);
                }
                reply.push_str(&citation_footer(&cites));
                let meta = json!({
                    "provider": pid,
                    "latency_ms": latency_ms,
                    "streamed": streamed,
                    "followups": followups,
                    "links": links,
                });
                self.workspace()?
                    .db
                    .add_message(&session, "assistant", &reply, Some(&meta))?;
                self.emit(
                    "message.created",
                    None,
                    json!({ "role": "assistant", "content": reply, "provider": pid, "meta": meta }),
                )?;
                self.touch_snapshot();
                return Ok(json!({
                    "reply": reply,
                    "proposals": created,
                    "approval": approval,
                    "tool": tool_result,
                    "mode": mode,
                    "provider": pid,
                    "context": extra,
                    "citations": cites,
                    "usage": {
                        "latency_ms": latency_ms,
                        "input_tokens": input_tokens,
                        "output_tokens": output_tokens,
                        "followups": followups,
                    },
                }));
            }
        }

        let mut turn =
            run_stub(&mode, &text, &root, &excludes).map_err(|e| ("AGENT".to_string(), e))?;
        let (extra, cites) = if is_stub_command(&text) {
            (String::new(), Vec::new())
        } else {
            self.retrieval_context(&text)
        };
        turn.reply.push_str(&citation_footer(&cites));
        if mode == "chat" {
            turn.proposals.clear();
        }

        let mut created = Vec::new();
        let mut links = cites.clone();
        let blocked: Vec<String> = turn
            .proposals
            .iter()
            .filter_map(|draft| {
                policy::denied_secret_path(&draft.path)
                    .map(|reason| format!("{} ({reason})", draft.path))
            })
            .collect();
        if !blocked.is_empty() {
            let reason = format!(
                "denied; nothing in this batch was written or proposed: {}",
                blocked.join("; ")
            );
            turn.proposals.clear();
            turn.reply.push_str(&format!("\n{reason}"));
            links.push(json!({ "kind": "denied", "reason": reason }));
        }
        let proposals = std::mem::take(&mut turn.proposals);
        for draft in proposals {
            let diags = gade_index::syntax_diagnostics(&draft.path, &draft.content);
            turn.reply.push_str(&diag_note(&diags));
            if matches!(mode.as_str(), "semi" | "full") {
                let path = self.workspace()?.ws.resolve(&draft.path)?;
                let before = std::fs::read(&path).unwrap_or_default();
                let base_hash = content_hash(&before);
                let write = self.file_write(json!({
                    "path": draft.path,
                    "content": draft.content,
                    "expected_hash": base_hash,
                    "idem": format!("agent-write:{}:{}", draft.path, ulid::Ulid::new()),
                }))?;
                created.push(json!({
                    "id": write.get("hash"),
                    "path": draft.path,
                    "applied": true,
                    "write": write,
                    "diagnostics": diags,
                    "diagnostics_source": "tree-sitter",
                }));
                links.push(json!({ "kind": "file", "path": draft.path, "applied": true }));
                continue;
            }
            let path = self.workspace()?.ws.resolve(&draft.path)?;
            let before = std::fs::read(&path).unwrap_or_default();
            let base_hash = content_hash(&before);
            let id = ulid::Ulid::new().to_string();
            self.workspace()?.db.insert_proposal(
                &id,
                &session,
                &draft.path,
                &base_hash,
                &draft.content,
            )?;
            self.emit(
                "proposal.created",
                None,
                json!({ "id": id, "path": draft.path, "base_hash": base_hash }),
            )?;
            created.push(json!({
                "id": id,
                "path": draft.path,
                "applied": false,
                "diagnostics": diags,
                "diagnostics_source": "tree-sitter",
            }));
            links.push(json!({ "kind": "proposal", "id": id, "path": draft.path }));
        }

        let mut tool_result = None;
        let mut approval = None;
        if let Some(tool) = turn.tool {
            let mut args = tool.args;
            if tool.name == "exec" {
                if let Some(dir) = exec_at.as_ref() {
                    let main = self.workspace()?.ws.root().to_path_buf();
                    if dir != &main {
                        if let Some(obj) = args.as_object_mut() {
                            obj.insert(
                                "cwd".into(),
                                json!(dir.to_string_lossy().to_string()),
                            );
                        }
                    }
                }
            }
            match self.invoke_tool(&mode, &session, &tool.name, args)? {
                ToolOutcome::Ran(v) => {
                    let _ = self.record_tool_body(&session, &tool.name, &v);
                    links.push(json!({
                        "kind": "tool",
                        "tool": tool.name,
                        "exit_code": v.get("exit_code"),
                    }));
                    tool_result = Some(v);
                }
                ToolOutcome::Pending(a) => {
                    links.push(json!({
                        "kind": "approval",
                        "id": a.get("id"),
                        "tool": tool.name,
                    }));
                    approval = Some(a);
                }
                ToolOutcome::Denied(reason) => {
                    links.push(json!({ "kind": "denied", "tool": tool.name, "reason": reason }));
                    tool_result = Some(json!({ "denied": true, "reason": reason }));
                }
            }
        }

        let meta = json!({ "links": links });
        self.workspace()?
            .db
            .add_message(&session, "assistant", &turn.reply, Some(&meta))?;

        self.emit(
            "message.created",
            None,
            json!({ "role": "assistant", "content": turn.reply, "meta": meta }),
        )?;

        self.touch_snapshot();
        Ok(json!({
            "reply": turn.reply,
            "proposals": created,
            "mode": mode,
            "tool": tool_result,
            "approval": approval,
            "links": links,
            "context": extra,
            "citations": cites,
        }))
    }

    fn tool_call(&mut self, params: Value) -> Result<Value, (String, String)> {
        let name = required_str(&params, "name")?;
        let args = params.get("args").cloned().unwrap_or(json!({}));
        let mode = self.workspace()?.db.mode()?;
        let session = self.workspace()?.session_id.clone();
        match self.invoke_tool(&mode, &session, &name, args)? {
            ToolOutcome::Ran(v) => Ok(v),
            ToolOutcome::Pending(a) => Ok(json!({ "pending_approval": a })),
            ToolOutcome::Denied(reason) => Err(("DENIED".into(), reason)),
        }
    }

    fn approval_resolve(&mut self, params: Value) -> Result<Value, (String, String)> {
        let id = required_str(&params, "id")?;
        let decision = required_str(&params, "decision")?;
        if !matches!(decision.as_str(), "allow" | "deny" | "allow_turn") {
            return Err((
                "BAD_PARAMS".into(),
                "decision must be allow|deny|allow_turn".into(),
            ));
        }
        let approval = self
            .workspace()?
            .db
            .get_approval(&id)?
            .ok_or(("NO_APPROVAL".into(), format!("unknown approval {id}")))?;
        if approval["status"].as_str() != Some("pending") {
            return Err(("BAD_STATE".into(), "approval is not pending".into()));
        }
        let risk = approval["risk"].as_str().unwrap_or("R2").to_string();
        let tool = approval["tool"].as_str().unwrap_or("").to_string();
        let payload = approval["payload"].clone();

        let stored = match decision.as_str() {
            "allow_turn" => "allow",
            other => other,
        };
        self.workspace()?.db.resolve_approval(&id, stored)?;

        if decision == "deny" {
            let session = self.workspace()?.session_id.clone();
            self.emit(
                "approval.resolved",
                None,
                json!({ "id": id, "decision": "deny", "tool": tool }),
            )?;
            self.audit(
                "approval.denied",
                Some(&session),
                &format!("denied {tool}"),
                &json!({ "id": id, "tool": tool, "risk": risk }),
            )?;
            return Ok(json!({
                "id": id,
                "decision": "deny",
                "reason": "user denied",
            }));
        }

        if decision == "allow_turn" {
            self.turn_allow.insert(risk.clone(), true);
        }

        self.emit(
            "approval.resolved",
            None,
            json!({ "id": id, "decision": decision, "tool": tool }),
        )?;

        let mode = self.workspace()?.db.mode()?;
        let session = self.workspace()?.session_id.clone();
        // Bound to the exact pending payload; re-run would need a new approval.
        let result = self.run_tool_now(&mode, &session, &tool, payload)?;
        let _ = self.record_tool_body(&session, &tool, &result);
        Ok(json!({
            "id": id,
            "decision": decision,
            "result": result,
        }))
    }

    fn invoke_tool(
        &mut self,
        mode: &str,
        session: &str,
        name: &str,
        args: Value,
    ) -> Result<ToolOutcome, (String, String)> {
        if self.cancelled.load(Ordering::SeqCst) {
            self.turn_allow.clear();
            return Ok(ToolOutcome::Denied("agent cancelled".into()));
        }
        if let Some(reason) = policy::denied_tool(name, &args) {
            return Ok(ToolOutcome::Denied(reason));
        }
        let risk = tool_risk(name).ok_or(("NO_TOOL".into(), format!("unknown tool {name}")))?;
        let policy = decision_for(mode, risk);
        if policy == "deny" {
            return Ok(ToolOutcome::Denied(format!(
                "{name} ({}) denied in {mode} mode",
                risk.as_str()
            )));
        }
        if policy == "ask" {
            if self.turn_allow.get(risk.as_str()).copied().unwrap_or(false) {
                return Ok(ToolOutcome::Ran(
                    self.run_tool_now(mode, session, name, args)?,
                ));
            }
            let hash = action_hash(name, &args);
            let id = ulid::Ulid::new().to_string();
            self.workspace()?.db.insert_approval(
                &id,
                session,
                name,
                risk.as_str(),
                &hash,
                &args,
            )?;
            let pending = json!({
                "id": id,
                "tool": name,
                "risk": risk.as_str(),
                "action_hash": hash,
                "payload": args,
            });
            self.emit("approval.required", None, pending.clone())?;
            return Ok(ToolOutcome::Pending(pending));
        }
        Ok(ToolOutcome::Ran(
            self.run_tool_now(mode, session, name, args)?,
        ))
    }

    fn run_tool_now(
        &mut self,
        mode: &str,
        _session: &str,
        name: &str,
        args: Value,
    ) -> Result<Value, (String, String)> {
        self.note_inflight(name)?;
        let result = self.run_tool_body(mode, _session, name, args);
        let _ = self.clear_inflight();
        result
    }

    fn run_computer(&mut self, name: &str, args: &Value) -> Result<Value, (String, String)> {
        match name {
            "computer_screenshot" => {
                let root = self.workspace()?.ws.root().to_path_buf();
                let dest = root
                    .join(".gade")
                    .join("computer")
                    .join(format!("shot-{}.bmp", ulid::Ulid::new()));
                let (width, height) = gade_platform::computer::screenshot(&dest)
                    .map_err(|e| ("COMPUTER".into(), e))?;
                let bytes = std::fs::read(&dest).map_err(|e| ("IO".into(), e.to_string()))?;
                let preview = if bytes.len() <= 1_200_000 {
                    b64(&bytes)
                } else {
                    String::new()
                };
                Ok(json!({
                    "path": dest.to_string_lossy(),
                    "width": width,
                    "height": height,
                    "preview_bmp_base64": preview,
                }))
            }
            "computer_click" => {
                let x = args
                    .get("x")
                    .and_then(|v| v.as_i64())
                    .ok_or(("BAD_PARAMS".into(), "x required".into()))? as i32;
                let y = args
                    .get("y")
                    .and_then(|v| v.as_i64())
                    .ok_or(("BAD_PARAMS".into(), "y required".into()))? as i32;
                gade_platform::computer::click(x, y).map_err(|e| ("COMPUTER".into(), e))?;
                Ok(json!({ "clicked": true, "x": x, "y": y }))
            }
            "computer_type" => {
                let text = required_str(args, "text")?;
                gade_platform::computer::type_text(&text).map_err(|e| ("COMPUTER".into(), e))?;
                Ok(json!({ "typed": text.chars().count() }))
            }
            "computer_key" => {
                let key = required_str(args, "key")?;
                gade_platform::computer::press_key(&key).map_err(|e| ("COMPUTER".into(), e))?;
                Ok(json!({ "key": key }))
            }
            other => Err(("NO_TOOL".into(), format!("unknown computer tool {other}"))),
        }
    }

    fn run_tool_body(
        &mut self,
        mode: &str,
        _session: &str,
        name: &str,
        args: Value,
    ) -> Result<Value, (String, String)> {
        let shown_tier = if name == "exec"
            && args.get("tier").and_then(|v| v.as_str()) == Some("sandboxed")
        {
            "sandboxed"
        } else {
            "direct"
        };
        self.emit(
            "tool.started",
            None,
            json!({ "tool": name, "args": args, "tier": shown_tier }),
        )?;
        let result = match name {
            "exec" => {
                if mode == "chat" {
                    return Err(("DENIED".into(), "exec denied in chat".into()));
                }
                let command = required_str(&args, "command")?;
                if let Some(reason) = policy::denied_command(&command) {
                    return Err(("DENIED".into(), reason));
                }
                let timeout_secs = args
                    .get("timeout_secs")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(tools::EXEC_TIMEOUT_SECS);
                let hint = args
                    .get("cwd")
                    .and_then(|v| v.as_str())
                    .or_else(|| args.get("worktree").and_then(|v| v.as_str()));
                let root = self.resolve_exec_dir(hint, None)?;
                let cancel = Arc::clone(&self.cancelled);
                let sandboxed = args.get("tier").and_then(|v| v.as_str()) == Some("sandboxed");
                if sandboxed {
                    let _ = git::ensure_exclude(
                        self.workspace()?.ws.root(),
                        ".gade/sandbox/",
                    );
                    gade_platform::sandbox::run(&root, &command, timeout_secs, Some(&cancel))
                        .map_err(|e| ("EXEC".into(), e))?
                } else {
                    run_exec_timed(&root, &command, timeout_secs, Some(&cancel))
                        .map_err(|e| ("EXEC".into(), e))?
                }
            }
            "read_file" => {
                let path = required_str(&args, "path")?;
                let full = self.workspace()?.ws.resolve(&path)?;
                let text =
                    std::fs::read_to_string(&full).map_err(|e| ("IO".into(), e.to_string()))?;
                let preview: String = text.chars().take(4000).collect();
                json!({ "path": path, "content": preview, "truncated": text.len() > preview.len() })
            }
            "list_dir" => {
                let rel = optional_str(&args, "path").unwrap_or_default();
                let excludes = self.workspace()?.db.excludes()?;
                let entries = list_entries(self.workspace()?.ws.root(), &rel, &excludes)
                    .map_err(|e| ("IO".into(), e))?;
                let entries: Vec<Value> = entries
                    .into_iter()
                    .map(|(name, path, is_dir)| json!({ "name": name, "path": path, "is_dir": is_dir }))
                    .collect();
                json!({ "entries": entries })
            }
            "search" => {
                let query = required_str(&args, "query")?;
                let sp = SearchParams {
                    query,
                    case_sensitive: false,
                    whole_word: false,
                    is_regex: false,
                    include: None,
                    exclude: None,
                };
                let (root, excludes) = {
                    let opened = self.workspace()?;
                    (opened.ws.root().to_path_buf(), opened.db.excludes()?)
                };
                let mut lines = Vec::new();
                let _hits = search::run_search(&root, &excludes, &sp, |hit| {
                    if policy::denied_secret_path(&hit.path).is_some() {
                        return;
                    }
                    lines.push(json!({
                        "path": hit.path,
                        "line": hit.line,
                        "preview": hit.preview,
                    }));
                })
                .map_err(|e| ("BAD_PARAMS".into(), e))?;
                json!({ "hits": lines.len(), "results": lines })
            }
            "git_status" => {
                let root = self.workspace()?.ws.root().to_path_buf();
                git::status(&root).map_err(|e| ("GIT".into(), e))?
            }
            "git_diff" => {
                let staged = args
                    .get("staged")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let root = self.workspace()?.ws.root().to_path_buf();
                git::diff(&root, staged).map_err(|e| ("GIT".into(), e))?
            }
            "memory_get" => {
                let topic = args.get("topic").and_then(|v| v.as_str());
                let root = self.workspace()?.ws.root().to_path_buf();
                memory::get(&root, topic).map_err(|e| ("MEMORY".into(), e))?
            }
            "propose_edit" => {
                json!({ "error": "use agent.send with propose; propose_edit is registered for catalog parity" })
            }
            "computer_screenshot" | "computer_click" | "computer_type" | "computer_key" => {
                if mode == "chat" {
                    return Err(("DENIED".into(), "computer use denied in chat".into()));
                }
                self.run_computer(name, &args)?
            }
            other => return Err(("NO_TOOL".into(), format!("unknown tool {other}"))),
        };
        self.emit(
            "tool.completed",
            None,
            json!({ "tool": name, "result": result }),
        )?;
        let session = self.workspace.as_ref().map(|w| w.session_id.clone());
        let _ = self.audit(
            "tool.completed",
            session.as_deref(),
            &format!("tool {name}"),
            &json!({ "tool": name }),
        );
        Ok(result)
    }

    fn audit(
        &mut self,
        kind: &str,
        session: Option<&str>,
        summary: &str,
        detail: &Value,
    ) -> Result<(), (String, String)> {
        self.global.append_audit(kind, session, summary, detail)?;
        Ok(())
    }

    fn session_revert(
        &mut self,
        only_path: Option<String>,
        params: &Value,
    ) -> Result<Value, (String, String)> {
        let mut dirty: HashSet<String> = params
            .get("dirty_paths")
            .and_then(|v| v.as_array())
            .map(|rows| {
                rows.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        for (path, content) in self.workspace()?.db.all_drafts()? {
            let on_disk = self
                .workspace()?
                .ws
                .resolve(&path)
                .ok()
                .and_then(|disk| std::fs::read_to_string(disk).ok())
                .unwrap_or_default();
            if content != on_disk {
                dirty.insert(path);
            }
        }
        let session = self.workspace()?.session_id.clone();
        let rows = self.workspace()?.db.journal_for_session(&session)?;
        // Last write per path wins as the checkpoint base (pre-image of first change).
        let mut first_preimage: std::collections::HashMap<String, (Vec<u8>, String)> =
            std::collections::HashMap::new();
        let mut last_after: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        for row in rows {
            if let Some(ref only) = only_path {
                if &row.path != only {
                    continue;
                }
            }
            first_preimage
                .entry(row.path.clone())
                .or_insert((row.before_bytes, row.before_hash));
            last_after.insert(row.path, row.after_hash);
        }
        if let Some(ref only) = only_path {
            if first_preimage.is_empty() {
                return Err((
                    "NO_JOURNAL".into(),
                    format!("no session journal entry for {only}"),
                ));
            }
        }
        let mut restored = Vec::new();
        let mut skipped = Vec::new();
        for (path, (before_bytes, _before_hash)) in first_preimage {
            if dirty.contains(&path) {
                skipped.push(json!({
                    "path": path,
                    "reason": "dirty_user_edit",
                }));
                continue;
            }
            let last = last_after.get(&path).cloned().unwrap_or_default();
            let disk_path = self.workspace()?.ws.resolve(&path)?;
            let current = std::fs::read(&disk_path).unwrap_or_default();
            let current_hash = content_hash(&current);
            if current_hash != last {
                skipped.push(json!({
                    "path": path,
                    "reason": "changed_since_session",
                    "current_hash": current_hash,
                    "session_hash": last,
                }));
                continue;
            }
            atomic_write(&disk_path, &before_bytes)
                .map_err(|e| ("IO".to_string(), format!("revert {path}: {e}")))?;
            let hash = content_hash(&before_bytes);
            if let Some(opened) = self.workspace.as_mut() {
                opened.self_writes.insert((path.clone(), hash.clone()));
            }
            self.emit(
                "file.changed",
                None,
                json!({ "path": path, "hash": hash, "actor": "revert" }),
            )?;
            restored.push(path);
        }
        Ok(json!({ "restored": restored, "skipped": skipped }))
    }

    fn proposal_accept(&mut self, params: Value) -> Result<Value, (String, String)> {
        let id = required_str(&params, "id")?;
        let prop = self
            .workspace()?
            .db
            .get_proposal(&id)?
            .ok_or(("NO_PROPOSAL".into(), format!("unknown proposal {id}")))?;
        if prop["status"].as_str() != Some("pending") {
            return Err(("BAD_STATE".into(), "proposal is not pending".into()));
        }
        let path = prop["path"].as_str().unwrap().to_string();
        let content = prop["content"].as_str().unwrap().to_string();
        let base_hash = prop["base_hash"].as_str().unwrap().to_string();
        let write = self.file_write(json!({
            "path": path,
            "content": content,
            "expected_hash": base_hash,
            "idem": format!("proposal-accept:{id}"),
        }))?;
        self.workspace()?.db.set_proposal_status(&id, "accepted")?;
        self.emit(
            "proposal.accepted",
            None,
            json!({ "id": id, "path": prop["path"], "hash": write["hash"] }),
        )?;
        Ok(json!({ "id": id, "status": "accepted", "write": write }))
    }

    fn proposal_accept_hunk(&mut self, params: Value) -> Result<Value, (String, String)> {
        let id = required_str(&params, "id")?;
        let hunk_index = params
            .get("hunk")
            .and_then(|v| v.as_u64())
            .ok_or(("BAD_PARAMS".into(), "missing hunk index".into()))?
            as usize;
        let prop = self
            .workspace()?
            .db
            .get_proposal(&id)?
            .ok_or(("NO_PROPOSAL".into(), format!("unknown proposal {id}")))?;
        if prop["status"].as_str() != Some("pending") {
            return Err(("BAD_STATE".into(), "proposal is not pending".into()));
        }
        let path = prop["path"].as_str().unwrap().to_string();
        let content = prop["content"].as_str().unwrap().to_string();
        let base_hash = prop["base_hash"].as_str().unwrap().to_string();
        let disk = self.workspace()?.ws.resolve(&path)?;
        let before = std::fs::read_to_string(&disk).unwrap_or_default();
        if content_hash(before.as_bytes()) != base_hash {
            return Err((
                "CONFLICT".into(),
                format!("{path} changed since proposal was created"),
            ));
        }
        let next = diff::apply_hunk(&before, &content, hunk_index)
            .map_err(|e| ("BAD_PARAMS".into(), e))?;
        let write = self.file_write(json!({
            "path": path,
            "content": next,
            "expected_hash": base_hash,
            "idem": format!("proposal-accept-hunk:{id}:{hunk_index}"),
        }))?;
        let disk_now = std::fs::read_to_string(&disk).unwrap_or_default();
        let still = diff::hunks(&disk_now, &content);
        if still.is_empty() {
            self.workspace()?.db.set_proposal_status(&id, "accepted")?;
        } else {
            self.workspace()?.db.update_proposal_content(
                &id,
                write["hash"].as_str().unwrap_or(""),
                &content,
            )?;
        }
        self.emit(
            "proposal.hunk_accepted",
            None,
            json!({ "id": id, "hunk": hunk_index, "hash": write["hash"] }),
        )?;
        Ok(json!({
            "id": id,
            "hunk": hunk_index,
            "write": write,
            "remaining_hunks": still.len(),
            "proposal": self.workspace()?.db.get_proposal(&id)?,
        }))
    }

    fn proposal_reject_hunk(&mut self, params: Value) -> Result<Value, (String, String)> {
        let id = required_str(&params, "id")?;
        let hunk_index = params
            .get("hunk")
            .and_then(|v| v.as_u64())
            .ok_or(("BAD_PARAMS".into(), "missing hunk index".into()))?
            as usize;
        let comment = optional_str(&params, "comment").unwrap_or_default();
        let prop = self
            .workspace()?
            .db
            .get_proposal(&id)?
            .ok_or(("NO_PROPOSAL".into(), format!("unknown proposal {id}")))?;
        if prop["status"].as_str() != Some("pending") {
            return Err(("BAD_STATE".into(), "proposal is not pending".into()));
        }
        let path = prop["path"].as_str().unwrap().to_string();
        let content = prop["content"].as_str().unwrap().to_string();
        let base_hash = prop["base_hash"].as_str().unwrap().to_string();
        let disk = self.workspace()?.ws.resolve(&path)?;
        let before = std::fs::read_to_string(&disk).unwrap_or_default();
        if content_hash(before.as_bytes()) != base_hash {
            return Err((
                "CONFLICT".into(),
                format!("{path} changed since proposal was created"),
            ));
        }
        let new_content =
            diff::drop_hunk(&before, &content, hunk_index).map_err(|e| ("BAD_PARAMS".into(), e))?;
        // Disk unchanged.
        if new_content == before || diff::hunks(&before, &new_content).is_empty() {
            self.workspace()?.db.set_proposal_status(&id, "rejected")?;
        } else {
            self.workspace()?
                .db
                .update_proposal_content(&id, &base_hash, &new_content)?;
        }
        self.emit(
            "proposal.hunk_rejected",
            None,
            json!({ "id": id, "hunk": hunk_index, "comment": comment, "path": path }),
        )?;
        Ok(json!({
            "id": id,
            "hunk": hunk_index,
            "status": "pending_or_rejected",
            "disk_unchanged": true,
            "proposal": self.workspace()?.db.get_proposal(&id)?,
        }))
    }

    fn search_replace(&mut self, params: Value) -> Result<Value, (String, String)> {
        let query = required_str(&params, "query")?;
        let replacement = required_str(&params, "replacement")?;
        let paths: Vec<String> = params
            .get("paths")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let dirty: Vec<String> = params
            .get("dirty_paths")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        if !dirty.is_empty() {
            return Err((
                "DIRTY_BUFFERS".to_string(),
                format!("refusing replace on dirty buffers: {}", dirty.join(", ")),
            ));
        }
        let sp = SearchParams {
            query,
            case_sensitive: params
                .get("case_sensitive")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            whole_word: params
                .get("whole_word")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            is_regex: params
                .get("regex")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            include: None,
            exclude: None,
        };
        let mut replaced = 0u32;
        let mut files = 0u32;
        for rel in paths {
            let path = self.workspace()?.ws.resolve(&rel)?;
            let before = std::fs::read_to_string(&path)
                .map_err(|e| ("IO".to_string(), format!("read {rel}: {e}")))?;
            let (after, count) = replace_in_file(&before, &sp, &replacement)
                .map_err(|e| ("BAD_PARAMS".to_string(), e))?;
            if count == 0 {
                continue;
            }
            let write_params = json!({
                "path": rel,
                "content": after,
                "expected_hash": content_hash(before.as_bytes()),
                "idem": format!("search-replace:{}:{}", rel, ulid::Ulid::new()),
            });
            self.file_write(write_params)?;
            replaced += count;
            files += 1;
        }
        Ok(json!({ "files": files, "replacements": replaced }))
    }

    pub fn emit(
        &mut self,
        event_type: &str,
        idem: Option<String>,
        payload: Value,
    ) -> Result<(), (String, String)> {
        let (session, project, seq) = {
            let opened = self
                .workspace
                .as_mut()
                .ok_or(("NO_WORKSPACE".to_string(), "open a workspace first".into()))?;
            opened.next_seq += 1;
            let seq = opened.next_seq;
            (opened.session_id.clone(), opened.project_id.clone(), seq)
        };
        let id = ulid::Ulid::new().to_string();
        let ts = now_ms();
        let opened = self.workspace.as_ref().unwrap();
        opened.db.append_event(
            seq,
            &id,
            EVENT_SCHEMA,
            &session,
            &project,
            None,
            idem.as_deref(),
            event_type,
            &payload,
        )?;
        let env = EventEnvelope {
            schema: EVENT_SCHEMA,
            id,
            seq,
            ts,
            session,
            project,
            causation: None,
            idem,
            event_type: event_type.to_string(),
            payload,
        };
        self.emitted.push(env);
        Ok(())
    }

    /// Record an external file change (from the watcher), skipping self-writes.
    pub fn note_external_change(&mut self, rel: &str, hash: &str) -> Result<(), (String, String)> {
        if let Some(opened) = self.workspace.as_mut() {
            if opened
                .self_writes
                .remove(&(rel.to_string(), hash.to_string()))
            {
                return Ok(());
            }
        }
        self.emit(
            "file.changed",
            None,
            json!({ "path": rel, "hash": hash, "actor": "external" }),
        )?;
        self.enqueue_reindex(rel);
        Ok(())
    }

    fn git_call(
        &mut self,
        result: Result<Value, git::GitFault>,
    ) -> Result<Value, (String, String)> {
        match result {
            Ok(value) => Ok(value),
            Err(git::GitFault::Auth(message)) => {
                self.raise_error("GIT_AUTH", &message)?;
                Err(("GIT_AUTH".into(), message))
            }
            Err(git::GitFault::Other(message)) => Err(("GIT".into(), message)),
        }
    }

    fn provider_key_status(&self, params: &Value) -> Result<Value, (String, String)> {
        let id = optional_str(params, "id").unwrap_or_else(|| "qwencloud".into());
        let secret_name = if let Some(cfg) = self.global.get_provider_config(&id)? {
            cfg["secret_name"].as_str().unwrap_or("").to_string()
        } else {
            providers::builtins()
                .into_iter()
                .find(|b| b["id"].as_str() == Some(id.as_str()))
                .and_then(|b| b["secret_name"].as_str().map(str::to_string))
                .unwrap_or_default()
        };
        if secret_name.is_empty() {
            return Ok(json!({ "id": id, "present": false, "usable": false }));
        }
        match gade_platform::secrets::get(&secret_name) {
            Ok(None) => Ok(json!({
                "id": id,
                "secret_name": secret_name,
                "present": false,
                "usable": false,
            })),
            Ok(Some(key)) => {
                if let Some(fault) = gade_platform::secrets::key_fault(&key) {
                    Ok(json!({
                        "id": id,
                        "secret_name": secret_name,
                        "present": true,
                        "usable": false,
                        "fault": fault,
                    }))
                } else {
                    Ok(json!({
                        "id": id,
                        "secret_name": secret_name,
                        "present": true,
                        "usable": true,
                    }))
                }
            }
            Err(e) => Err(("SECRETS".into(), e)),
        }
    }

    fn resolve_exec_dir(
        &self,
        hint: Option<&str>,
        session: Option<&str>,
    ) -> Result<std::path::PathBuf, (String, String)> {
        let root = self.workspace()?.ws.root().to_path_buf();
        let stored = if hint.is_none() {
            if let Some(session) = session.filter(|value| !value.is_empty()) {
                self.workspace()?.db.session_worktree(session)?
            } else {
                None
            }
        } else {
            None
        };
        let chosen = hint
            .filter(|value| !value.is_empty())
            .map(str::to_string)
            .or(stored);
        let Some(chosen) = chosen else {
            return Ok(root);
        };
        if let Ok(canon_root) = root.canonicalize() {
            let candidate = {
                let path = std::path::PathBuf::from(&chosen);
                if path.is_absolute() {
                    path
                } else {
                    root.join(path)
                }
            };
            if let Ok(canon) = candidate.canonicalize() {
                if canon == canon_root {
                    return Ok(root);
                }
                let managed = canon_root.join(".gade").join("worktrees");
                if canon.starts_with(&managed) && canon.is_dir() {
                    return Ok(canon);
                }
            }
        }
        Err((
            "DENIED".into(),
            "exec directory must be the workspace or a worktree under .gade/worktrees".into(),
        ))
    }

    fn checked_worktree(&self, raw: &str) -> Result<std::path::PathBuf, (String, String)> {
        let path = self.resolve_exec_dir(Some(raw), None)?;
        let root = self
            .workspace()?
            .ws
            .root()
            .canonicalize()
            .map_err(|e| ("IO".into(), e.to_string()))?;
        if path.canonicalize().unwrap_or(path.clone()) == root {
            return Err((
                "DENIED".into(),
                "worktree must live under .gade/worktrees".into(),
            ));
        }
        Ok(path)
    }

    fn workspace(&self) -> Result<&OpenedWorkspace, (String, String)> {
        self.workspace
            .as_ref()
            .ok_or(("NO_WORKSPACE".to_string(), "open a workspace first".into()))
    }
}

fn resolve_pending_journal(ws: &Workspace, db: &WorkspaceDb) -> Result<(), (String, String)> {
    for row in db.pending_journal()? {
        let path = ws.resolve(&row.path)?;
        let on_disk = std::fs::read(&path).unwrap_or_default();
        let hash = content_hash(&on_disk);
        if hash == row.after_hash {
            let result = json!({
                "path": row.path,
                "hash": row.after_hash,
                "bytes": on_disk.len(),
            });
            db.mark_journal_applied(&row.id, &result)?;
        }
        // else leave pending — crash between journal and rename
    }
    Ok(())
}

enum ToolOutcome {
    Ran(Value),
    Pending(Value),
    Denied(String),
}

fn citation_footer(cites: &[Value]) -> String {
    if cites.is_empty() {
        return String::new();
    }
    let mut out = String::from("\n");
    for cite in cites {
        let path = cite.get("path").and_then(|v| v.as_str()).unwrap_or("");
        let line = cite.get("line").and_then(|v| v.as_i64()).unwrap_or(0);
        if !path.is_empty() {
            out.push_str(&format!("{path}:{line}\n"));
        }
    }
    out
}

fn diag_note(diags: &[Value]) -> String {
    if diags.is_empty() {
        return String::new();
    }
    let mut out = String::from("\ntree-sitter:");
    for diag in diags.iter().take(4) {
        let line = diag.get("line").and_then(|v| v.as_i64()).unwrap_or(0);
        let message = diag
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("syntax error");
        out.push_str(&format!(" {line}: {message};"));
    }
    out
}

fn reject_stored_api_key(api_key: &str) -> Result<(), (String, String)> {
    if gade_platform::secrets::looks_like_error_secret(api_key) {
        return Err((
            "BAD_KEY".into(),
            gade_platform::secrets::BAD_API_KEY_MESSAGE.into(),
        ));
    }
    Ok(())
}

fn reject_new_api_key(api_key: &str) -> Result<&str, (String, String)> {
    let api_key = api_key.trim();
    if api_key.is_empty() {
        return Err((
            "BAD_KEY".into(),
            "API key is empty. Paste the real Qwen Token Plan key and click Save Qwen.".into(),
        ));
    }
    reject_stored_api_key(api_key)?;
    Ok(api_key)
}

fn b64(bytes: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut i = 0;
    while i + 3 <= bytes.len() {
        let n = ((bytes[i] as u32) << 16) | ((bytes[i + 1] as u32) << 8) | bytes[i + 2] as u32;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(T[((n >> 6) & 63) as usize] as char);
        out.push(T[(n & 63) as usize] as char);
        i += 3;
    }
    let rest = bytes.len() - i;
    if rest == 1 {
        let n = (bytes[i] as u32) << 16;
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push('=');
        out.push('=');
    } else if rest == 2 {
        let n = ((bytes[i] as u32) << 16) | ((bytes[i + 1] as u32) << 8);
        out.push(T[((n >> 18) & 63) as usize] as char);
        out.push(T[((n >> 12) & 63) as usize] as char);
        out.push(T[((n >> 6) & 63) as usize] as char);
        out.push('=');
    }
    out
}

fn required_str(params: &Value, key: &str) -> Result<String, (String, String)> {
    params
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| {
            (
                "BAD_PARAMS".to_string(),
                format!("missing string parameter: {key}"),
            )
        })
}

fn optional_str(params: &Value, key: &str) -> Option<String> {
    params.get(key).and_then(Value::as_str).map(str::to_string)
}

fn same_workspace_root(root: &std::path::Path, path: &str) -> bool {
    std::path::PathBuf::from(path)
        .canonicalize()
        .map(|canon| canon == root)
        .unwrap_or(false)
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Mutex, MutexGuard};

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn lock_env() -> MutexGuard<'static, ()> {
        ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn req(id: u64, method: &str, params: Value) -> Request {
        Request {
            id,
            method: method.to_string(),
            params,
        }
    }

    fn temp_data() -> PathBuf {
        let n = TEST_SEQ.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("gade-test-data-{}-{}", std::process::id(), n));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fresh_state(guard: &MutexGuard<'_, ()>) -> (State, PathBuf) {
        let _ = guard;
        let data = temp_data();
        std::env::set_var("GADE_DATA_DIR", &data);
        let global = GlobalDb::open_at(data.join("global.db")).unwrap();
        (State::with_global(global), data)
    }

    fn temp_workspace(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gade-core-{}-{}-{}",
            std::process::id(),
            tag,
            TEST_SEQ.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
        dir
    }

    fn open(tag: &str, guard: &MutexGuard<'_, ()>) -> (State, PathBuf) {
        let (mut st, _data) = fresh_state(guard);
        let dir = temp_workspace(tag);
        let resp = st.dispatch(req(
            1,
            "workspace.open",
            json!({ "path": dir.to_string_lossy() }),
        ));
        assert!(resp.ok, "open failed: {:?}", resp.error);
        assert_eq!(
            resp.result
                .as_ref()
                .and_then(|r| r.get("index"))
                .and_then(|v| v.as_str()),
            Some("background"),
            "workspace.open must return before indexing finishes"
        );
        (st, dir)
    }

    #[test]
    fn hello_reports_protocol_version() {
        let g = lock_env();
        let (mut st, _) = fresh_state(&g);
        let resp = st.dispatch(req(1, "hello", json!({})));
        assert!(resp.ok);
        assert_eq!(
            resp.result.unwrap()["protocol"].as_u64(),
            Some(u64::from(protocol::PROTOCOL))
        );
    }

    #[test]
    fn opens_and_lists() {
        let g = lock_env();
        let (mut st, _dir) = open("list", &g);
        let resp = st.dispatch(req(2, "dir.list", json!({ "path": "src" })));
        assert!(resp.ok);
        let entries = resp.result.unwrap()["entries"].clone();
        assert_eq!(entries[0]["name"], "main.rs");
        assert_eq!(entries[0]["is_dir"], false);
    }

    #[test]
    fn reads_and_writes_roundtrip() {
        let g = lock_env();
        let (mut st, dir) = open("rw", &g);
        let read = st.dispatch(req(2, "file.read", json!({ "path": "src/main.rs" })));
        assert!(read.ok);
        let hash = read.result.as_ref().unwrap()["hash"]
            .as_str()
            .unwrap()
            .to_string();

        let write = st.dispatch(req(
            3,
            "file.write",
            json!({ "path": "src/main.rs", "content": "fn main() { println!(\"hi\"); }\n", "expected_hash": hash }),
        ));
        assert!(write.ok, "write failed: {:?}", write.error);
        assert_eq!(
            std::fs::read_to_string(dir.join("src/main.rs")).unwrap(),
            "fn main() { println!(\"hi\"); }\n"
        );
    }

    #[test]
    fn write_leaves_journal_row() {
        let g = lock_env();
        let (mut st, _dir) = open("journal", &g);
        let read = st.dispatch(req(2, "file.read", json!({ "path": "src/main.rs" })));
        let hash = read.result.unwrap()["hash"].as_str().unwrap().to_string();
        let write = st.dispatch(req(
            3,
            "file.write",
            json!({
                "path": "src/main.rs",
                "content": "x\n",
                "expected_hash": hash,
                "idem": "idem-journal-1"
            }),
        ));
        assert!(write.ok);
        let row = st
            .workspace
            .as_ref()
            .unwrap()
            .db
            .find_journal_by_idem("idem-journal-1")
            .unwrap()
            .expect("journal row");
        assert_eq!(row.status, "applied");
        assert_eq!(row.path, "src/main.rs");
    }

    #[test]
    fn idempotent_write_does_not_rewrite() {
        let g = lock_env();
        let (mut st, dir) = open("idem", &g);
        let hash = content_hash(b"fn main() {}\n");
        let first = st.dispatch(req(
            2,
            "file.write",
            json!({
                "path": "src/main.rs",
                "content": "one\n",
                "expected_hash": hash,
                "idem": "same-key"
            }),
        ));
        assert!(first.ok);
        std::fs::write(dir.join("src/main.rs"), "tampered\n").unwrap();
        let second = st.dispatch(req(
            3,
            "file.write",
            json!({
                "path": "src/main.rs",
                "content": "two\n",
                "expected_hash": content_hash(b"tampered\n"),
                "idem": "same-key"
            }),
        ));
        assert!(second.ok);
        assert_eq!(
            second.result.unwrap()["hash"],
            first.result.unwrap()["hash"]
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("src/main.rs")).unwrap(),
            "tampered\n"
        );
    }

    #[test]
    fn refuses_stale_write() {
        let g = lock_env();
        let (mut st, dir) = open("stale", &g);
        std::fs::write(dir.join("src/main.rs"), "changed elsewhere\n").unwrap();
        let resp = st.dispatch(req(
            2,
            "file.write",
            json!({ "path": "src/main.rs", "content": "x", "expected_hash": "sha256:0000" }),
        ));
        assert!(!resp.ok);
        assert_eq!(resp.error.unwrap().code, "CONFLICT");
        assert_eq!(
            std::fs::read_to_string(dir.join("src/main.rs")).unwrap(),
            "changed elsewhere\n"
        );
    }

    #[test]
    fn refuses_paths_outside_the_workspace() {
        let g = lock_env();
        let (mut st, _dir) = open("escape", &g);
        for bad in [
            "../secret.txt",
            "src/../../secret.txt",
            "C:/Windows/win.ini",
            "/etc/passwd",
        ] {
            let resp = st.dispatch(req(9, "file.read", json!({ "path": bad })));
            assert!(!resp.ok, "{bad} should be refused");
            assert_eq!(resp.error.unwrap().code, "BAD_PATH", "{bad}");
        }
    }

    #[test]
    fn requires_a_workspace_first() {
        let g = lock_env();
        let (mut st, _) = fresh_state(&g);
        let resp = st.dispatch(req(1, "file.read", json!({ "path": "a.txt" })));
        assert_eq!(resp.error.unwrap().code, "NO_WORKSPACE");
    }

    #[test]
    fn subscribe_replays_from_cursor() {
        let g = lock_env();
        let (mut st, _dir) = open("sub", &g);
        let _ = st.take_emitted();
        let read = st.dispatch(req(2, "file.read", json!({ "path": "src/main.rs" })));
        let hash = read.result.unwrap()["hash"].as_str().unwrap().to_string();
        st.dispatch(req(
            3,
            "file.write",
            json!({ "path": "src/main.rs", "content": "a\n", "expected_hash": hash }),
        ));
        let _ = st.take_emitted();
        let sub = st.dispatch(req(4, "events.subscribe", json!({ "last_seq": 0 })));
        assert!(sub.ok);
        let replay = st.take_subscribe_replay().unwrap();
        assert!(replay.iter().any(|e| e.event_type == "workspace.opened"));
        assert!(replay.iter().any(|e| e.event_type == "file.changed"));
    }

    #[test]
    fn hides_gitignored_and_exclude() {
        let g = lock_env();
        let (mut st, dir) = open("ignore", &g);
        std::fs::write(dir.join(".gitignore"), "secret.txt\n").unwrap();
        std::fs::write(dir.join("secret.txt"), "nope").unwrap();
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(dir.join(".git/config"), "x").unwrap();
        let resp = st.dispatch(req(2, "dir.list", json!({ "path": "" })));
        assert!(resp.ok);
        let names: Vec<String> = resp.result.unwrap()["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["name"].as_str().unwrap().to_string())
            .collect();
        assert!(!names.iter().any(|n| n == "secret.txt"));
        assert!(!names.iter().any(|n| n == ".git"));
    }

    #[test]
    fn search_finds_hits() {
        let g = lock_env();
        let (mut st, dir) = open("search", &g);
        std::fs::write(dir.join("src/main.rs"), "hello world\nhello again\n").unwrap();
        let resp = st.dispatch(req(
            2,
            "search.start",
            json!({ "query": "hello", "case_sensitive": false }),
        ));
        assert!(resp.ok, "{:?}", resp.error);
        assert_eq!(resp.result.unwrap()["hits"], 2);
        let emitted = st.take_emitted();
        assert!(emitted.iter().any(|e| e.event_type == "search.hit"));
        assert!(emitted.iter().any(|e| e.event_type == "search.completed"));
    }

    #[test]
    fn refuses_newer_schema() {
        let data = temp_data();
        let db_path = data.join("global.db");
        {
            let conn = rusqlite::Connection::open(&db_path).unwrap();
            conn.execute_batch(
                "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT);
                 INSERT INTO meta VALUES ('schema_major', '99');
                 INSERT INTO meta VALUES ('schema_minor', '0');",
            )
            .unwrap();
        }
        let err = match GlobalDb::open_at(db_path) {
            Ok(_) => panic!("expected SCHEMA_NEWER"),
            Err(e) => e,
        };
        assert_eq!(err.0, "SCHEMA_NEWER");
    }

    #[test]
    fn too_large_file_read() {
        let g = lock_env();
        let (mut st, dir) = open("large", &g);
        assert_eq!(MAX_FILE_BYTES, 50 * 1024 * 1024);
        let big = dir.join("big.bin");
        std::fs::write(&big, b"x").unwrap();
        let resp = st.dispatch(req(2, "file.read", json!({ "path": "big.bin" })));
        assert!(resp.ok);
    }

    #[test]
    fn semi_writes_and_session_revert() {
        let g = lock_env();
        let (mut st, dir) = open("semi", &g);
        assert!(
            st.dispatch(req(
                2,
                "mode.set",
                json!({ "mode": "semi", "confirm": true })
            ))
            .ok
        );
        let send = st.dispatch(req(
            3,
            "agent.send",
            json!({
                "text": "{\"tool\":\"propose\",\"path\":\"src/main.rs\",\"content\":\"fn main() { semi }\\n\"}"
            }),
        ));
        assert!(send.ok, "{:?}", send.error);
        assert!(send.result.unwrap()["proposals"][0]["applied"]
            .as_bool()
            .unwrap());
        assert_eq!(
            std::fs::read_to_string(dir.join("src/main.rs")).unwrap(),
            "fn main() { semi }\n"
        );
        let file_rev = st.dispatch(req(4, "file.revert", json!({ "path": "src/main.rs" })));
        assert!(file_rev.ok, "{:?}", file_rev.error);
        assert!(file_rev.result.unwrap()["restored"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p == "src/main.rs"));
        assert_eq!(
            std::fs::read_to_string(dir.join("src/main.rs")).unwrap(),
            "fn main() {}\n"
        );
    }

    #[test]
    fn memory_roundtrip_and_providers_and_secrets() {
        let g = lock_env();
        let (mut st, dir) = open("mem", &g);
        let set = st.dispatch(req(
            2,
            "memory.set",
            json!({ "content": "# Notes\nprefer tabs\n" }),
        ));
        assert!(set.ok, "{:?}", set.error);
        let get = st.dispatch(req(3, "memory.get", json!({})));
        assert!(get.ok);
        assert!(get.result.unwrap()["content"]
            .as_str()
            .unwrap()
            .contains("prefer tabs"));
        assert!(dir.join(".gade/memory.md").is_file());

        let providers = st.dispatch(req(4, "providers.list", json!({})));
        assert!(providers.ok);
        let builtins = providers.result.unwrap();
        let ids: Vec<&str> = builtins["builtins"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|b| b["id"].as_str())
            .collect();
        assert_eq!(ids.len(), 6);
        assert!(ids.contains(&"qwencloud"));
        assert!(ids.contains(&"qwencloud-anthropic"));
        let qwen = builtins["builtins"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["id"] == "qwencloud")
            .unwrap();
        assert_eq!(
            qwen["default_endpoint"],
            "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1"
        );
        assert_eq!(qwen["default_model"], "qwen3.7-plus");
        assert_eq!(qwen["secret_name"], "provider-qwencloud");
        let qwen_anthropic = builtins["builtins"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["id"] == "qwencloud-anthropic")
            .unwrap();
        assert_eq!(
            qwen_anthropic["default_endpoint"],
            "https://token-plan.maas.qwencloudapi.com/apps/anthropic"
        );
        assert_eq!(qwen_anthropic["family"], "anthropic");
        assert_eq!(qwen_anthropic["default_model"], "qwen3.7-plus");
        assert_eq!(qwen_anthropic["secret_name"], "provider-qwencloud");
        assert!(ids.contains(&"openrouter"));
        assert!(ids.contains(&"ollama"));
        let built = st.dispatch(req(
            5,
            "providers.build_request",
            json!({
                "family": "openai",
                "model": "gpt-test",
                "text": "hi",
            }),
        ));
        assert!(built.ok, "{:?}", built.error);

        let secret_name = format!("test-{}", std::process::id());
        let put = st.dispatch(req(
            6,
            "secrets.set",
            json!({ "name": secret_name, "value": "sk-test-not-logged" }),
        ));
        assert!(put.ok, "{:?}", put.error);
        let present = st.dispatch(req(7, "secrets.get", json!({ "name": secret_name })));
        assert!(present.ok);
        let present_body = present.result.unwrap();
        assert_eq!(present_body["present"], true);
        // Value must not appear in the response.
        assert!(present_body.get("value").is_none());
        let audit = st.dispatch(req(8, "audit.list", json!({ "limit": 20 })));
        assert!(audit.ok);
        let dump = format!("{:?}", audit.result.unwrap());
        assert!(!dump.contains("sk-test-not-logged"));
        let _ = st.dispatch(req(9, "secrets.delete", json!({ "name": secret_name })));
    }

    struct SecretCleanup(String);

    impl Drop for SecretCleanup {
        fn drop(&mut self) {
            let _ = gade_platform::secrets::delete(&self.0);
        }
    }

    #[test]
    fn stored_fault_text_is_bad_key() {
        let fault = reject_stored_api_key("NO_IPC: Tauri IPC is not available").unwrap_err();
        assert_eq!(fault.0, "BAD_KEY");
        assert!(fault.1.contains("Save Qwen"), "{}", fault.1);
        assert!(reject_stored_api_key("sk-real-token").is_ok());
        assert!(reject_stored_api_key("").is_ok());
        let empty = reject_new_api_key("  ").unwrap_err();
        assert_eq!(empty.0, "BAD_KEY");
    }

    #[test]
    fn configure_rejects_fault_text_and_replaces_secret() {
        let g = lock_env();
        let (mut st, _data) = fresh_state(&g);
        let secret_name = format!(
            "gade-badkey-{}-{}",
            std::process::id(),
            TEST_SEQ.fetch_add(1, Ordering::SeqCst)
        );
        let _cleanup = SecretCleanup(secret_name.clone());
        let endpoint = "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1";
        let fault_text = "NO_IPC: Tauri IPC is not available in this page, so commands cannot run.";
        let bad = st.dispatch(req(
            1,
            "providers.configure",
            json!({
                "id": "qwencloud",
                "family": "openai",
                "endpoint": endpoint,
                "model": "qwen-plus",
                "api_key": fault_text,
                "secret_name": secret_name,
            }),
        ));
        assert!(!bad.ok);
        let err = bad.error.expect("fault");
        assert_eq!(err.code, "BAD_KEY");
        assert!(err.message.contains("Save Qwen"), "{}", err.message);
        assert!(gade_platform::secrets::get(&secret_name).unwrap().is_none());

        let empty = st.dispatch(req(
            2,
            "providers.configure",
            json!({
                "id": "qwencloud",
                "family": "openai",
                "endpoint": endpoint,
                "model": "qwen-plus",
                "api_key": "  ",
                "secret_name": secret_name,
            }),
        ));
        assert!(!empty.ok);
        assert_eq!(empty.error.expect("empty fault").code, "BAD_KEY");

        let denied = st.dispatch(req(
            3,
            "secrets.set",
            json!({ "name": secret_name, "value": "PROVIDER: provider HTTP error: Bad Header" }),
        ));
        assert!(!denied.ok);
        assert_eq!(denied.error.expect("secrets fault").code, "BAD_KEY");
        assert!(gade_platform::secrets::get(&secret_name).unwrap().is_none());

        let first = st.dispatch(req(
            4,
            "providers.configure",
            json!({
                "id": "qwencloud",
                "family": "openai",
                "endpoint": endpoint,
                "model": "qwen-plus",
                "api_key": "sk-first-key",
                "secret_name": secret_name,
            }),
        ));
        assert!(first.ok, "{:?}", first.error);
        assert_eq!(
            gade_platform::secrets::get(&secret_name)
                .unwrap()
                .as_deref(),
            Some("sk-first-key")
        );
        let second = st.dispatch(req(
            5,
            "providers.configure",
            json!({
                "id": "qwencloud",
                "family": "openai",
                "endpoint": endpoint,
                "model": "qwen-plus",
                "api_key": "sk-second-key",
                "secret_name": secret_name,
            }),
        ));
        assert!(second.ok, "{:?}", second.error);
        assert_eq!(
            gade_platform::secrets::get(&secret_name)
                .unwrap()
                .as_deref(),
            Some("sk-second-key")
        );
    }

    #[test]
    fn chat_refuses_a_previously_stored_fault_text() {
        let g = lock_env();
        let (mut st, _data) = fresh_state(&g);
        let secret_name = format!(
            "gade-chatkey-{}-{}",
            std::process::id(),
            TEST_SEQ.fetch_add(1, Ordering::SeqCst)
        );
        let _cleanup = SecretCleanup(secret_name.clone());
        let stored = "NO_IPC: Tauri IPC is not available in this page";
        gade_platform::secrets::set_raw_for_test(&secret_name, stored).unwrap();
        let configured = st.dispatch(req(
            1,
            "providers.configure",
            json!({
                "id": "qwencloud",
                "family": "openai",
                "endpoint": "http://127.0.0.1:1/v1",
                "model": "qwen-plus",
                "secret_name": secret_name,
            }),
        ));
        assert!(configured.ok, "{:?}", configured.error);
        let chat = st.dispatch(req(
            2,
            "providers.chat",
            json!({ "id": "qwencloud", "text": "hello" }),
        ));
        assert!(!chat.ok);
        let err = chat.error.expect("chat fault");
        assert_eq!(err.code, "BAD_KEY");
        assert!(err.message.contains("Save Qwen"), "{}", err.message);
        assert!(!err.message.contains("NO_IPC"), "{}", err.message);
        assert!(!err.message.contains("HTTP"), "{}", err.message);
        assert_eq!(
            gade_platform::secrets::get(&secret_name)
                .unwrap()
                .as_deref(),
            Some(stored)
        );
        let status = st.dispatch(req(3, "providers.key_status", json!({ "id": "qwencloud" })));
        assert!(status.ok, "{:?}", status.error);
        let body = status.result.expect("status");
        assert_eq!(body["present"], true);
        assert_eq!(body["usable"], false);
        assert_eq!(body["fault"], "NO_IPC");
        assert!(body.get("value").is_none());
    }

    #[test]
    fn terminal_run_full_direct() {
        let g = lock_env();
        let (mut st, _dir) = open("term", &g);
        assert!(
            st.dispatch(req(
                2,
                "mode.set",
                json!({
                    "mode": "full",
                    "confirm": true,
                    "direct_ack": DIRECT_ACK,
                }),
            ))
            .ok
        );
        let run = st.dispatch(req(
            3,
            "terminal.run",
            json!({ "command": "echo term-ok", "pty": true }),
        ));
        assert!(run.ok, "{:?}", run.error);
        let body = run.result.unwrap();
        assert_eq!(body["tier"], "direct");
        assert_eq!(body["pty"], true);
        assert!(body["stdout"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .contains("term-ok"));
    }

    #[test]
    fn git_status_on_non_repo() {
        let g = lock_env();
        let (mut st, _dir) = open("nogit", &g);
        let resp = st.dispatch(req(2, "git.status", json!({})));
        assert!(resp.ok, "{:?}", resp.error);
        assert_eq!(resp.result.unwrap()["repo"], false);
    }

    #[test]
    fn journal_list_and_exec_timeout() {
        let g = lock_env();
        let (mut st, _dir) = open("journ", &g);
        assert!(
            st.dispatch(req(
                2,
                "mode.set",
                json!({
                    "mode": "full",
                    "confirm": true,
                    "direct_ack": DIRECT_ACK,
                }),
            ))
            .ok
        );
        let send = st.dispatch(req(
            3,
            "agent.send",
            json!({
                "text": "{\"tool\":\"propose\",\"path\":\"src/main.rs\",\"content\":\"fn main() { j }\\n\"}"
            }),
        ));
        assert!(send.ok, "{:?}", send.error);
        let journal = st.dispatch(req(4, "journal.list", json!({})));
        assert!(journal.ok, "{:?}", journal.error);
        assert!(!journal.result.unwrap()["entries"]
            .as_array()
            .unwrap()
            .is_empty());
        let timed = st.dispatch(req(
            5,
            "tool.call",
            json!({
                "name": "exec",
                "args": { "command": "ping -n 5 127.0.0.1 >nul", "timeout_secs": 1 }
            }),
        ));
        assert!(timed.ok, "{:?}", timed.error);
        let body = timed.result.unwrap();
        assert_eq!(body["timed_out"], true);
        assert_eq!(body["tree_kill"], true);
    }

    #[test]
    fn mode_downgrade_is_immediate() {
        let g = lock_env();
        let (mut st, _dir) = open("down", &g);
        assert!(
            st.dispatch(req(
                2,
                "mode.set",
                json!({ "mode": "review", "confirm": true })
            ))
            .ok
        );
        let down = st.dispatch(req(3, "mode.set", json!({ "mode": "chat" })));
        assert!(down.ok, "{:?}", down.error);
        assert_eq!(down.result.unwrap()["mode"], "chat");
    }

    #[test]
    fn agent_cancel_blocks_tools() {
        let g = lock_env();
        let (mut st, _dir) = open("cancel", &g);
        assert!(
            st.dispatch(req(
                2,
                "mode.set",
                json!({
                    "mode": "full",
                    "confirm": true,
                    "direct_ack": DIRECT_ACK,
                }),
            ))
            .ok
        );
        assert!(st.dispatch(req(3, "agent.cancel", json!({}))).ok);
        let call = st.dispatch(req(
            4,
            "tool.call",
            json!({ "name": "exec", "args": { "command": "echo no" } }),
        ));
        assert!(!call.ok);
        assert_eq!(call.error.unwrap().code, "DENIED");
    }

    #[test]
    fn tools_catalog_has_twelve() {
        let g = lock_env();
        let (mut st, _dir) = open("tools", &g);
        let resp = st.dispatch(req(2, "tools.list", json!({})));
        assert!(resp.ok);
        let tools = resp.result.unwrap()["tools"].as_array().unwrap().clone();
        assert_eq!(tools.len(), 12);
        assert!(tools.iter().any(|t| t["name"] == "computer_click"));
    }

    #[test]
    fn computer_click_is_denied_in_chat() {
        let g = lock_env();
        let (mut st, _dir) = open("computer-chat", &g);
        let resp = st.dispatch(req(
            2,
            "agent.send",
            json!({ "text": "{\"tool\":\"computer_click\",\"x\":1,\"y\":1}" }),
        ));
        assert!(resp.ok, "{:?}", resp.error);
        let body = resp.result.unwrap();
        assert_eq!(body["tool"]["denied"], true);
    }

    #[test]
    fn integration_rewards_follow_user_turns() {
        let g = lock_env();
        let (mut st, _dir) = open("rewards", &g);
        let sent = st.dispatch(req(2, "agent.send", json!({ "text": "search main" })));
        assert!(sent.ok, "{:?}", sent.error);
        let status = st.dispatch(req(3, "rewards.status", json!({})));
        assert!(status.ok, "{:?}", status.error);
        let body = status.result.unwrap();
        assert_eq!(body["turns"], 1);
        assert_eq!(body["points"], 10);
    }

    #[test]
    fn functional_invite_roundtrip_and_compact() {
        let g = lock_env();
        let (mut st, dir) = open("invite", &g);
        let created = st.dispatch(req(2, "invite.create", json!({})));
        assert!(created.ok, "{:?}", created.error);
        let code = created.result.as_ref().unwrap()["code"].as_str().unwrap().to_string();
        assert!(code.starts_with("gade-"));
        let listed = st.dispatch(req(3, "invite.list", json!({})));
        assert!(listed.ok, "{:?}", listed.error);
        let invites = listed.result.unwrap()["invites"].as_array().unwrap().clone();
        assert!(invites.iter().any(|row| row["code"] == code));
        assert!(dir.join(".gade").join("invites.json").is_file());
        let compact = st.dispatch(req(4, "context.compact", json!({})));
        assert!(compact.ok, "{:?}", compact.error);
        assert_eq!(compact.result.unwrap()["ok"], true);
    }

    #[test]
    fn exec_asks_in_review_runs_after_allow() {
        let g = lock_env();
        let (mut st, _dir) = open("exec-ask", &g);
        assert!(
            st.dispatch(req(
                2,
                "mode.set",
                json!({ "mode": "review", "confirm": true })
            ))
            .ok
        );
        let send = st.dispatch(req(
            3,
            "agent.send",
            json!({ "text": "{\"tool\":\"exec\",\"command\":\"echo gade-m4\"}" }),
        ));
        assert!(send.ok, "{:?}", send.error);
        let approval = send.result.unwrap()["approval"].clone();
        assert!(approval.is_object(), "{approval}");
        let aid = approval["id"].as_str().unwrap().to_string();
        let resolved = st.dispatch(req(
            4,
            "approval.resolve",
            json!({ "id": aid, "decision": "allow" }),
        ));
        assert!(resolved.ok, "{:?}", resolved.error);
        let out = resolved.result.unwrap()["result"].clone();
        assert_eq!(out["tier"], "direct");
        assert!(!out["timed_out"].as_bool().unwrap());
        let stdout = out["stdout"].as_str().unwrap().to_lowercase();
        assert!(stdout.contains("gade-m4"), "{stdout}");
    }

    #[test]
    fn chat_denies_exec() {
        let g = lock_env();
        let (mut st, _dir) = open("exec-deny", &g);
        let send = st.dispatch(req(
            2,
            "agent.send",
            json!({ "text": "{\"tool\":\"exec\",\"command\":\"echo no\"}" }),
        ));
        assert!(send.ok);
        let tool = send.result.unwrap()["tool"].clone();
        assert_eq!(tool["denied"], true);
    }

    #[test]
    fn full_requires_direct_ack_then_runs_exec() {
        let g = lock_env();
        let (mut st, _dir) = open("full-ack", &g);
        let bare = st.dispatch(req(
            2,
            "mode.set",
            json!({ "mode": "full", "confirm": true }),
        ));
        assert!(!bare.ok);
        assert_eq!(bare.error.unwrap().code, "DIRECT_ACK_REQUIRED");
        assert!(
            st.dispatch(req(
                3,
                "mode.set",
                json!({
                    "mode": "full",
                    "confirm": true,
                    "direct_ack": DIRECT_ACK,
                }),
            ))
            .ok
        );
        let send = st.dispatch(req(
            4,
            "agent.send",
            json!({ "text": "{\"tool\":\"exec\",\"command\":\"echo full-ok\"}" }),
        ));
        assert!(send.ok, "{:?}", send.error);
        let result = send.result.unwrap();
        let tool = &result["tool"];
        assert!(tool["stdout"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .contains("full-ok"));
        assert!(result.get("approval").map(|a| a.is_null()).unwrap_or(true));
    }

    #[test]
    fn chat_refuses_propose_review_accepts() {
        let g = lock_env();
        let (mut st, dir) = open("agent", &g);
        assert_eq!(
            st.dispatch(req(2, "mode.get", json!({}))).result.unwrap()["mode"],
            "chat"
        );
        let chat = st.dispatch(req(
            3,
            "agent.send",
            json!({
                "text": "{\"tool\":\"propose\",\"path\":\"src/main.rs\",\"content\":\"fn main() { /* proposed */ }\\n\"}"
            }),
        ));
        assert!(chat.ok);
        assert!(chat.result.unwrap()["proposals"]
            .as_array()
            .unwrap()
            .is_empty());

        let bump = st.dispatch(req(4, "mode.set", json!({ "mode": "review" })));
        assert!(!bump.ok);
        assert_eq!(bump.error.unwrap().code, "CONFIRM_REQUIRED");
        assert!(
            st.dispatch(req(
                5,
                "mode.set",
                json!({ "mode": "review", "confirm": true })
            ))
            .ok
        );

        let propose = st.dispatch(req(
            6,
            "agent.send",
            json!({
                "text": "{\"tool\":\"propose\",\"path\":\"src/main.rs\",\"content\":\"fn main() { /* proposed */ }\\n\"}"
            }),
        ));
        assert!(propose.ok, "{:?}", propose.error);
        let pid = propose.result.unwrap()["proposals"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let accept = st.dispatch(req(7, "proposal.accept", json!({ "id": pid })));
        assert!(accept.ok, "{:?}", accept.error);
        assert_eq!(
            std::fs::read_to_string(dir.join("src/main.rs")).unwrap(),
            "fn main() { /* proposed */ }\n"
        );
    }

    #[test]
    fn reject_hunk_leaves_disk_unchanged() {
        let g = lock_env();
        let (mut st, dir) = open("hunk-reject", &g);
        std::fs::write(dir.join("src/main.rs"), "a\nb\nc\nd\n").unwrap();
        assert!(
            st.dispatch(req(
                2,
                "mode.set",
                json!({ "mode": "review", "confirm": true })
            ))
            .ok
        );
        let propose = st.dispatch(req(
            3,
            "agent.send",
            json!({
                "text": "{\"tool\":\"propose\",\"path\":\"src/main.rs\",\"content\":\"a\\nB\\nc\\nD\\n\"}"
            }),
        ));
        assert!(propose.ok, "{:?}", propose.error);
        let pid = propose.result.unwrap()["proposals"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let hunks = st.dispatch(req(4, "proposal.hunks", json!({ "id": pid })));
        assert!(hunks.ok, "{:?}", hunks.error);
        assert!(
            !hunks
                .result
                .as_ref()
                .unwrap()["hunks"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        let before = std::fs::read_to_string(dir.join("src/main.rs")).unwrap();
        let reject = st.dispatch(req(
            5,
            "proposal.reject_hunk",
            json!({ "id": pid, "hunk": 0 }),
        ));
        assert!(reject.ok, "{:?}", reject.error);
        assert_eq!(reject.result.unwrap()["disk_unchanged"], true);
        assert_eq!(
            std::fs::read_to_string(dir.join("src/main.rs")).unwrap(),
            before
        );
    }

    #[test]
    fn pause_returns_quickly() {
        let g = lock_env();
        let (mut st, _dir) = open("pause", &g);
        let t0 = std::time::Instant::now();
        let pause = st.dispatch(req(2, "agent.pause", json!({})));
        assert!(pause.ok, "{:?}", pause.error);
        assert!(pause.result.unwrap()["paused"].as_bool().unwrap());
        assert!(t0.elapsed() < std::time::Duration::from_secs(1));
    }

    #[test]
    fn index_retrieves_symbol_and_skips_secret() {
        let g = lock_env();
        let (mut st, _data) = fresh_state(&g);
        let dir = temp_workspace("idx");
        std::fs::write(
            dir.join("src/main.rs"),
            "fn hybrid_marker_alpha() {}\nfn caller() { hybrid_marker_alpha(); }\n",
        )
        .unwrap();
        std::fs::write(dir.join(".env"), "API_KEY=supersecretvalue\n").unwrap();
        std::fs::write(dir.join("notes.txt"), "plain_text_marker\n").unwrap();
        let opened = st.dispatch(req(
            1,
            "workspace.open",
            json!({ "path": dir.to_string_lossy() }),
        ));
        assert!(opened.ok, "{:?}", opened.error);
        assert_eq!(opened.result.unwrap()["index"], "background");
        let waited = st.dispatch(req(2, "index.wait", json!({ "timeout_ms": 20000 })));
        assert!(waited.ok, "{:?}", waited.error);
        let hits = st.dispatch(req(
            3,
            "index.retrieve",
            json!({ "query": "hybrid_marker_alpha", "limit": 8 }),
        ));
        assert!(hits.ok, "{:?}", hits.error);
        let paths = hits.result.unwrap()["hits"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|h| h["path"].as_str().map(str::to_string))
            .collect::<Vec<_>>();
        assert!(paths.iter().any(|p| p == "src/main.rs"), "{paths:?}");
        let secret = st.dispatch(req(
            4,
            "index.retrieve",
            json!({ "query": "supersecretvalue" }),
        ));
        assert!(secret.ok, "{:?}", secret.error);
        assert!(secret.result.unwrap()["hits"]
            .as_array()
            .unwrap()
            .is_empty());
        let defs = st.dispatch(req(
            5,
            "index.definition",
            json!({ "name": "hybrid_marker_alpha" }),
        ));
        assert!(defs.ok, "{:?}", defs.error);
        assert!(defs.result.unwrap()["definitions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["path"] == "src/main.rs"));
        let again = st.dispatch(req(
            6,
            "index.retrieve",
            json!({ "query": "hybrid_marker_alpha", "limit": 8 }),
        ));
        let rows = again.result.unwrap()["hits"].as_array().unwrap().clone();
        assert!(rows.iter().any(|h| {
            h["signature"]
                .as_str()
                .unwrap_or("")
                .contains("hybrid_marker_alpha")
        }));
        assert!(rows
            .iter()
            .all(|h| h["related"].as_array().is_some_and(|r| r.len() <= 4)));
    }

    #[test]
    fn second_open_keeps_the_same_session() {
        let g = lock_env();
        let (mut st, dir) = open("reopen", &g);
        let session = st.workspace.as_ref().unwrap().session_id.clone();
        let again = st.dispatch(req(
            2,
            "workspace.open",
            json!({ "path": dir.to_string_lossy() }),
        ));
        assert!(again.ok, "{:?}", again.error);
        assert_eq!(again.result.unwrap()["session"], session);
        assert!(st.workspace.as_ref().unwrap().index.is_some());
    }

    #[test]
    fn restore_interrupts_inflight_tool_without_replay() {
        let g = lock_env();
        let (mut st, dir) = open("noreplay", &g);
        assert!(st.dispatch(req(2, "session.snapshot", json!({}))).ok);
        st.workspace
            .as_ref()
            .unwrap()
            .db
            .meta_set(
                "inflight_tool",
                r#"{"tool":"exec","command":"echo SHOULD_NOT_RUN"}"#,
            )
            .unwrap();
        let marker = dir.join("should_not_exist.txt");
        let restored = st.dispatch(req(3, "session.restore", json!({})));
        assert!(restored.ok, "{:?}", restored.error);
        let body = restored.result.unwrap();
        assert_eq!(body["replayed"], false);
        assert_eq!(body["interrupted_tools"][0]["tool"], "exec");
        assert_eq!(body["interrupted_tools"][0]["replayed"], false);
        assert!(!marker.exists());
        let events = st.take_emitted();
        assert!(events.iter().any(|e| e.event_type == "tool.interrupted"));
        assert!(!events.iter().any(|e| e.event_type == "tool.completed"));
        let left = st
            .workspace
            .as_ref()
            .unwrap()
            .db
            .meta_get("inflight_tool")
            .unwrap()
            .unwrap_or_default();
        assert!(left.trim().is_empty(), "{left}");
        let second = st.dispatch(req(4, "session.restore", json!({})));
        assert!(second.ok, "{:?}", second.error);
        assert!(second.result.unwrap()["interrupted_tools"]
            .as_array()
            .unwrap()
            .is_empty());
    }

    #[test]
    fn agent_write_reports_syntax_diagnostics() {
        let g = lock_env();
        let (mut st, dir) = open("syntax", &g);
        assert!(
            st.dispatch(req(
                2,
                "mode.set",
                json!({ "mode": "semi", "confirm": true })
            ))
            .ok
        );
        let broken = st.dispatch(req(
            3,
            "agent.send",
            json!({
                "text": "{\"tool\":\"propose\",\"path\":\"src/main.rs\",\"content\":\"fn main( {\\n\"}"
            }),
        ));
        assert!(broken.ok, "{:?}", broken.error);
        let write = broken.result.unwrap()["proposals"][0]["write"].clone();
        let diags = write["diagnostics"].as_array().expect("diagnostics");
        assert!(!diags.is_empty(), "{write}");
        assert_eq!(diags[0]["source"], "tree-sitter");
        assert_eq!(diags[0]["kind"], "error");
        assert!(std::fs::read_to_string(dir.join("src/main.rs"))
            .unwrap()
            .contains("fn main("));
        let valid = st.dispatch(req(
            4,
            "agent.send",
            json!({
                "text": "{\"tool\":\"propose\",\"path\":\"src/ok.rs\",\"content\":\"fn ok() {}\\n\"}"
            }),
        ));
        assert!(valid.ok, "{:?}", valid.error);
        let ok_write = &valid.result.unwrap()["proposals"][0]["write"];
        assert!(
            ok_write.get("diagnostics").is_none()
                || ok_write["diagnostics"].as_array().unwrap().is_empty()
        );
    }

    #[test]
    fn acp_hello_does_not_require_a_workspace() {
        let g = lock_env();
        let (mut st, _) = fresh_state(&g);
        let hello = st.dispatch(req(1, "acp.hello", json!({ "client": "future", "protocol": 1 })));
        assert!(hello.ok, "{:?}", hello.error);
        let body = hello.result.unwrap();
        assert_eq!(body["protocol"], "gade-acp");
        assert_eq!(body["engines"][1]["id"], "qwencloud");
    }

    #[test]
    fn sandboxed_exec_runs_and_deny_still_wins() {
        let g = lock_env();
        let (mut st, _dir) = open("sbx", &g);
        assert!(st
            .dispatch(req(
                2,
                "mode.set",
                json!({
                    "mode": "full",
                    "confirm": true,
                    "direct_ack": DIRECT_ACK,
                }),
            ))
            .ok);
        let denied = st.dispatch(req(
            3,
            "tool.call",
            json!({
                "name": "exec",
                "args": { "command": "git reset --hard", "tier": "sandboxed" }
            }),
        ));
        assert!(!denied.ok);
        assert_eq!(denied.error.unwrap().code, "DENIED");
        let ran = st.dispatch(req(
            4,
            "tool.call",
            json!({
                "name": "exec",
                "args": { "command": "echo sandbox-ok", "tier": "sandboxed" }
            }),
        ));
        assert!(ran.ok, "{:?}", ran.error);
        let body = ran.result.unwrap();
        assert_eq!(body["tier"], "sandboxed");
        assert_eq!(body["constraints"]["appcontainer"], false);
        assert!(body["stdout"]
            .as_str()
            .unwrap()
            .to_lowercase()
            .contains("sandbox-ok"));
        let tier = st.dispatch(req(5, "exec.tier", json!({})));
        let tier = tier.result.unwrap();
        assert_eq!(tier["sandboxed_status"], "partial");
        assert_eq!(tier["enforced"]["appcontainer"], false);
        assert_eq!(tier["default_tier"], "direct");
    }

    #[test]
    fn second_session_can_bind_a_worktree() {
        let g = lock_env();
        let (mut st, dir) = open("wt", &g);
        let git = |args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(&dir)
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@example.com")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@example.com")
                .output()
                .unwrap();
            assert!(out.status.success(), "{args:?} {}", String::from_utf8_lossy(&out.stderr));
        };
        git(&["init"]);
        git(&["config", "user.email", "t@example.com"]);
        git(&["config", "user.name", "t"]);
        git(&["add", "src/main.rs"]);
        git(&["commit", "-m", "init"]);
        let added = st.dispatch(req(2, "git.worktree.add", json!({ "name": "agent_b" })));
        assert!(added.ok, "{:?}", added.error);
        let path = added.result.unwrap()["path"].as_str().unwrap().to_string();
        let created = st.dispatch(req(
            3,
            "session.create",
            json!({ "kind": "agent", "worktree": path }),
        ));
        assert!(created.ok, "{:?}", created.error);
        let session = created.result.unwrap()["session"].as_str().unwrap().to_string();
        assert!(st
            .dispatch(req(
                4,
                "mode.set",
                json!({
                    "mode": "full",
                    "confirm": true,
                    "direct_ack": DIRECT_ACK,
                }),
            ))
            .ok);
        let ran = st.dispatch(req(
            5,
            "agent.send",
            json!({
                "text": "{\"tool\":\"exec\",\"command\":\"echo wt-ok > marker.txt\"}",
                "worktree": path,
                "session": session,
            }),
        ));
        assert!(ran.ok, "{:?}", ran.error);
        let marker = std::path::PathBuf::from(&path).join("marker.txt");
        let body = std::fs::read_to_string(&marker).unwrap_or_default();
        assert!(body.to_lowercase().contains("wt-ok"), "{body} at {marker:?}");
        assert!(!dir.join("marker.txt").exists());
        let removed = st.dispatch(req(
            6,
            "git.worktree.remove",
            json!({ "path": path, "force": true }),
        ));
        assert!(removed.ok, "{:?}", removed.error);
    }
}
