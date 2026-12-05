//! The window side of the bridge.
//!
//! The window never touches the file system. It spawns `gade-core` (D-13), speaks the
//! newline-delimited JSON protocol over its stdin/stdout, and returns whatever the
//! core says. If the core dies, the window stays up: that is the whole point of the
//! process boundary.

use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

/// Minimal boot log (FR-OBS-001). Written to %LOCALAPPDATA%\gade\boot.log so that a
/// failure to start the core is diagnosable after the fact, not only on screen.
fn log(message: &str) {
    let dir = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|_| std::env::temp_dir())
        .join("gade");
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut file) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("boot.log"))
    {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let _ = writeln!(file, "{millis} {message}");
    }
}

struct Core {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl Drop for Core {
    fn drop(&mut self) {
        // Never leave an orphaned core behind (FR-EXEC-005).
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

static CORE: Mutex<Option<Core>> = Mutex::new(None);

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "gade-core.exe"
    } else {
        "gade-core"
    }
}

/// Where the core binary lives. Packaged builds get it next to the executable
/// (sidecar); a development build gets it from cargo's target directory.
fn locate_core() -> Result<PathBuf, String> {
    let mut tried: Vec<String> = Vec::new();

    if let Ok(explicit) = std::env::var("GADE_CORE_BIN") {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Ok(path);
        }
        tried.push(path.display().to_string());
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sidecar = dir.join(exe_name());
            if sidecar.is_file() {
                return Ok(sidecar);
            }
            tried.push(sidecar.display().to_string());
        }
    }

    // apps/desktop/src-tauri -> apps/desktop -> apps -> repository root
    for profile in ["release", "debug"] {
        let candidate = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../target")
            .join(profile)
            .join(exe_name());
        if candidate.is_file() {
            return Ok(candidate);
        }
        tried.push(candidate.display().to_string());
    }

    Err(format!(
        "gade-core was not found. Build it with `cargo build -p gade-core`, or set GADE_CORE_BIN. Tried: {}",
        tried.join(", ")
    ))
}

fn start_core() -> Result<Core, String> {
    let path = match locate_core() {
        Ok(path) => path,
        Err(e) => {
            log(&format!("core not found: {e}"));
            return Err(e);
        }
    };
    log(&format!("starting core at {}", path.display()));
    let mut child = Command::new(&path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("cannot start {}: {e}", path.display()))?;

    let stdin = child.stdin.take().ok_or("core has no stdin")?;
    let stdout = BufReader::new(child.stdout.take().ok_or("core has no stdout")?);

    Ok(Core {
        child,
        stdin,
        stdout,
        next_id: 1,
    })
}

impl Core {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;

        let mut request = serde_json::to_string(&json!({ "id": id, "method": method, "params": params }))
            .map_err(|e| e.to_string())?;
        request.push('\n');

        self.stdin
            .write_all(request.as_bytes())
            .map_err(|e| format!("core write failed: {e}"))?;
        self.stdin
            .flush()
            .map_err(|e| format!("core flush failed: {e}"))?;

        let mut line = String::new();
        let read = self
            .stdout
            .read_line(&mut line)
            .map_err(|e| format!("core read failed: {e}"))?;
        if read == 0 {
            return Err("gade-core exited".into());
        }
        serde_json::from_str(&line).map_err(|e| format!("bad response from core: {e}"))
    }
}

fn call_blocking(method: &str, params: Value) -> Result<Value, String> {
    // M0: one request in flight at a time. M1 replaces this with a reader thread and a
    // pending-request map so that the core can stream events while a call is open.
    let mut guard = CORE.lock().map_err(|_| "core lock poisoned".to_string())?;
    if guard.is_none() {
        *guard = Some(start_core()?);
    }
    let core = guard.as_mut().expect("core was just started");

    match core.call(method, params) {
        Ok(response) => Ok(response),
        Err(e) => {
            log(&format!("{method} failed: {e}"));
            // Drop the dead process so the next call starts a fresh one.
            *guard = None;
            Err(e)
        }
    }
}

#[tauri::command]
async fn core_call(method: String, params: Option<Value>) -> Result<Value, String> {
    let params = params.unwrap_or_else(|| json!({}));
    tauri::async_runtime::spawn_blocking(move || call_blocking(&method, params))
        .await
        .map_err(|e| format!("core task failed: {e}"))?
}

#[tauri::command]
fn core_status() -> Value {
    match CORE.lock() {
        Ok(guard) => match guard.as_ref() {
            Some(core) => json!({ "running": true, "pid": core.child.id() }),
            None => json!({ "running": false }),
        },
        Err(_) => json!({ "running": false, "error": "lock poisoned" }),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    log("window starting");
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![core_call, core_status])
        .run(tauri::generate_context!())
        .expect("failed to start the GADE window");
}
