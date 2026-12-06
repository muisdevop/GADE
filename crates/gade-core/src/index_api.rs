//! `index.*` RPCs. Parsing stays on the index worker; these calls only read SQLite.

use crate::State;
use serde_json::{json, Value};
use std::thread;
use std::time::{Duration, Instant};

impl State {
    pub(crate) fn index_status(&mut self) -> Result<Value, (String, String)> {
        let queued = self
            .workspace
            .as_ref()
            .and_then(|w| w.index.as_ref().map(|i| i.queued()))
            .unwrap_or(0);
        let mut st = gade_index::status(self.workspace()?.db.conn()).map_err(index_fault)?;
        if let Some(obj) = st.as_object_mut() {
            obj.insert("queued".into(), json!(queued));
        }
        Ok(st)
    }

    pub(crate) fn index_rebuild(&mut self) -> Result<Value, (String, String)> {
        let index = self
            .workspace()?
            .index
            .as_ref()
            .ok_or(("INDEX".into(), "index worker is not running".to_string()))?;
        index.enqueue(crate::index_worker::Cmd::Reconcile { force: true });
        Ok(json!({ "queued": true }))
    }

    pub(crate) fn index_symbols_rpc(&mut self, params: &Value) -> Result<Value, (String, String)> {
        let path = optional_str(params, "path");
        let query = optional_str(params, "query");
        let limit = params.get("limit").and_then(|v| v.as_u64()).unwrap_or(200) as usize;
        let rows = gade_index::symbols(
            self.workspace()?.db.conn(),
            path.as_deref(),
            query.as_deref(),
            limit,
        )
        .map_err(index_fault)?;
        Ok(json!({ "symbols": rows }))
    }

    pub(crate) fn index_definition(&mut self, params: &Value) -> Result<Value, (String, String)> {
        let name = required_str(params, "name")?;
        let rows =
            gade_index::definition(self.workspace()?.db.conn(), &name).map_err(index_fault)?;
        Ok(json!({ "name": name, "definitions": rows }))
    }

    pub(crate) fn index_references(&mut self, params: &Value) -> Result<Value, (String, String)> {
        let name = required_str(params, "name")?;
        let rows =
            gade_index::references(self.workspace()?.db.conn(), &name).map_err(index_fault)?;
        Ok(json!({ "name": name, "references": rows }))
    }

    pub(crate) fn index_retrieve(&mut self, params: &Value) -> Result<Value, (String, String)> {
        let query = required_str(params, "query")?;
        let limit = params.get("limit").and_then(|v| v.as_u64()).unwrap_or(8) as usize;
        let explicit = params
            .get("semantic")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let semantic = explicit || gade_index::embed_env_enabled();
        let hits = gade_index::retrieve_with(self.workspace()?.db.conn(), &query, limit, semantic)
            .map_err(index_fault)?;
        Ok(json!({
            "query": query,
            "hits": hits,
            "embed": {
                "enabled": semantic,
                "kind": if semantic { "char-ngram" } else { "off" },
                "model": null,
                "note": "Character n-gram overlap is a stand-in. A local embedding model is not bundled. Pass semantic:true or set GADE_EMBEDDINGS=1. True vector embeddings can replace this scorer later without changing index.retrieve.",
            }
        }))
    }

    pub(crate) fn index_wait(&mut self, params: &Value) -> Result<Value, (String, String)> {
        let timeout_ms = params
            .get("timeout_ms")
            .and_then(|v| v.as_u64())
            .unwrap_or(20_000)
            .clamp(1, 120_000);
        let start = Instant::now();
        loop {
            self.drain_index_notes();
            let st = self.index_status()?;
            let state = st.get("state").and_then(|v| v.as_str()).unwrap_or("");
            let queued = st.get("queued").and_then(|v| v.as_u64()).unwrap_or(0);
            if state == "error" {
                let msg = st
                    .get("error")
                    .and_then(|v| v.as_str())
                    .unwrap_or("index failed")
                    .to_string();
                return Err(("INDEX".into(), msg));
            }
            if state == "ready" && queued == 0 {
                return Ok(st);
            }
            if start.elapsed() >= Duration::from_millis(timeout_ms) {
                return Err((
                    "TIMEOUT".into(),
                    format!(
                        "index not ready after {timeout_ms}ms (state={state}, queued={queued})"
                    ),
                ));
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    pub(crate) fn retrieval_context(&self, query: &str) -> (String, Vec<Value>) {
        const BUDGET: usize = 1_600;
        const HITS: usize = 4;
        const SNIPPET: usize = 160;
        let Some(opened) = self.workspace.as_ref() else {
            return (String::new(), Vec::new());
        };
        let Ok(hits) = gade_index::retrieve(opened.db.conn(), query, HITS) else {
            return (String::new(), Vec::new());
        };
        let mut out = String::from("\n\nRetrieved:\n");
        let mut cites = Vec::new();
        for hit in hits {
            let path = hit.get("path").and_then(|v| v.as_str()).unwrap_or("");
            if path.is_empty() || crate::policy::denied_secret_path(path).is_some() {
                continue;
            }
            let line = hit.get("line").and_then(|v| v.as_i64()).unwrap_or(0);
            let signature = hit.get("signature").and_then(|v| v.as_str()).unwrap_or("");
            let snippet = hit.get("snippet").and_then(|v| v.as_str()).unwrap_or("");
            let shown = if signature.is_empty() {
                snippet
            } else {
                signature
            };
            let shown: String = shown.chars().take(SNIPPET).collect();
            let shown = shown.replace('\n', " ");
            let row = format!("- {path}:{line} {shown}\n");
            if out.len() + row.len() > BUDGET {
                break;
            }
            out.push_str(&row);
            cites.push(json!({ "kind": "cite", "path": path, "line": line }));
        }
        if cites.is_empty() {
            (String::new(), Vec::new())
        } else {
            (out, cites)
        }
    }
}

fn index_fault(err: String) -> (String, String) {
    ("INDEX".into(), err)
}

fn required_str(params: &Value, key: &str) -> Result<String, (String, String)> {
    super::required_str(params, key)
}

fn optional_str(params: &Value, key: &str) -> Option<String> {
    super::optional_str(params, key)
}
