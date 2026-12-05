//! Request dispatch. Deliberately free of I/O so it can be tested without a process.

pub mod protocol;
pub mod server;
pub mod workspace;

use gade_platform::{atomic_write, content_hash};
use protocol::{Request, Response};
use serde_json::{json, Value};
use workspace::Workspace;

pub struct State {
    workspace: Option<Workspace>,
}

impl Default for State {
    fn default() -> Self {
        Self::new()
    }
}

impl State {
    pub fn new() -> Self {
        Self { workspace: None }
    }

    pub fn dispatch(&mut self, req: Request) -> Response {
        let id = req.id;
        match self.handle(&req.method, req.params) {
            Ok(result) => Response::ok(id, result),
            Err((code, message)) => Response::err(id, &code, message),
        }
    }

    fn handle(&mut self, method: &str, params: Value) -> Result<Value, (String, String)> {
        match method {
            "hello" => Ok(json!({
                "name": "gade-core",
                "version": env!("CARGO_PKG_VERSION"),
                "protocol": protocol::PROTOCOL,
            })),

            "workspace.open" => {
                let path = required_str(&params, "path")?;
                let ws = Workspace::open(&path)?;
                let entries = list_dir(&ws, "")?;
                let root = ws.root().to_string_lossy().to_string();
                self.workspace = Some(ws);
                Ok(json!({ "root": root, "entries": entries }))
            }

            "dir.list" => {
                let rel = optional_str(&params, "path").unwrap_or_default();
                let ws = self.workspace()?;
                Ok(json!({ "entries": list_dir(ws, &rel)? }))
            }

            "file.read" => {
                let rel = required_str(&params, "path")?;
                let path = self.workspace()?.resolve(&rel)?;
                let bytes = std::fs::read(&path)
                    .map_err(|e| ("IO".to_string(), format!("read {rel}: {e}")))?;
                let text = String::from_utf8(bytes)
                    .map_err(|_| ("NOT_UTF8".to_string(), format!("{rel} is not UTF-8")))?;
                let hash = content_hash(text.as_bytes());
                Ok(json!({ "path": rel, "content": text, "hash": hash }))
            }

            "file.write" => {
                let rel = required_str(&params, "path")?;
                let content = required_str(&params, "content")?;
                let expected = optional_str(&params, "expected_hash");
                let path = self.workspace()?.resolve(&rel)?;

                if let Some(expected) = expected {
                    let current = match std::fs::read(&path) {
                        Ok(bytes) => content_hash(&bytes),
                        Err(_) => content_hash(b""),
                    };
                    if current != expected {
                        return Err((
                            "CONFLICT".to_string(),
                            format!(
                                "{rel} changed on disk since it was opened (current={current})"
                            ),
                        ));
                    }
                }

                atomic_write(&path, content.as_bytes())
                    .map_err(|e| ("IO".to_string(), format!("write {rel}: {e}")))?;
                Ok(json!({
                    "path": rel,
                    "hash": content_hash(content.as_bytes()),
                    "bytes": content.len(),
                }))
            }

            other => Err(("NO_METHOD".to_string(), format!("unknown method: {other}"))),
        }
    }

    fn workspace(&self) -> Result<&Workspace, (String, String)> {
        self.workspace
            .as_ref()
            .ok_or(("NO_WORKSPACE".to_string(), "open a workspace first".into()))
    }
}

fn list_dir(ws: &Workspace, rel: &str) -> Result<Value, (String, String)> {
    let dir = ws.resolve(rel)?;
    let mut entries = Vec::new();
    for entry in
        std::fs::read_dir(&dir).map_err(|e| ("IO".to_string(), format!("list {rel}: {e}")))?
    {
        let entry = entry.map_err(|e| ("IO".to_string(), e.to_string()))?;
        let name = entry.file_name().to_string_lossy().to_string();
        if name == ".git" {
            continue;
        }
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        let child_rel = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        entries.push(json!({ "name": name, "path": child_rel, "is_dir": is_dir }));
    }
    entries.sort_by(|a, b| {
        let ad = a["is_dir"].as_bool().unwrap_or(false);
        let bd = b["is_dir"].as_bool().unwrap_or(false);
        bd.cmp(&ad).then_with(|| {
            a["name"]
                .as_str()
                .unwrap_or("")
                .to_lowercase()
                .cmp(&b["name"].as_str().unwrap_or("").to_lowercase())
        })
    });
    Ok(Value::Array(entries))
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn req(id: u64, method: &str, params: Value) -> Request {
        Request {
            id,
            method: method.to_string(),
            params,
        }
    }

    fn temp_workspace(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("gade-core-{}-{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
        dir
    }

    fn open(tag: &str) -> (State, std::path::PathBuf) {
        let dir = temp_workspace(tag);
        let mut st = State::new();
        let resp = st.dispatch(req(
            1,
            "workspace.open",
            json!({ "path": dir.to_string_lossy() }),
        ));
        assert!(resp.ok, "open failed: {:?}", resp.error);
        (st, dir)
    }

    #[test]
    fn hello_reports_protocol_version() {
        let mut st = State::new();
        let resp = st.dispatch(req(1, "hello", json!({})));
        assert!(resp.ok);
        assert_eq!(
            resp.result.unwrap()["protocol"].as_u64(),
            Some(u64::from(protocol::PROTOCOL))
        );
    }

    #[test]
    fn opens_and_lists() {
        let (mut st, _dir) = open("list");
        let resp = st.dispatch(req(2, "dir.list", json!({ "path": "src" })));
        assert!(resp.ok);
        let entries = resp.result.unwrap()["entries"].clone();
        assert_eq!(entries[0]["name"], "main.rs");
        assert_eq!(entries[0]["is_dir"], false);
    }

    #[test]
    fn reads_and_writes_roundtrip() {
        let (mut st, dir) = open("rw");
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
    fn refuses_stale_write() {
        let (mut st, dir) = open("stale");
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
        let (mut st, _dir) = open("escape");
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
        let mut st = State::new();
        let resp = st.dispatch(req(1, "file.read", json!({ "path": "a.txt" })));
        assert_eq!(resp.error.unwrap().code, "NO_WORKSPACE");
    }
}
