//! The window side of the bridge.
//!
//! One `gade-core` process per workspace path. A second window that opens the same
//! folder attaches to that process (one writer for SQLite and the index). A different
//! folder gets its own core. The window never touches the file system.

use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::thread;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, WebviewUrl, WebviewWindowBuilder, Window, WindowEvent};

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

struct Pending {
    tx: Sender<Value>,
}

struct Core {
    child: Child,
    writer: Mutex<gade_platform::PipeStream>,
    next_id: u64,
    pending: Arc<Mutex<HashMap<u64, Pending>>>,
    pipe_name: String,
}

impl Drop for Core {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Shared {
    dead: AtomicBool,
    windows: Mutex<HashSet<String>>,
    root: Mutex<Option<String>>,
}

struct Slot {
    core: Mutex<Core>,
    shared: Shared,
}

struct Registry {
    by_label: HashMap<String, Arc<Slot>>,
    by_root: HashMap<String, Arc<Slot>>,
}

enum Plan {
    Attach(Arc<Slot>),
    Reuse(Arc<Slot>),
    Spawn,
}

static REGISTRY: LazyLock<Mutex<Registry>> = LazyLock::new(|| {
    Mutex::new(Registry {
        by_label: HashMap::new(),
        by_root: HashMap::new(),
    })
});

/// React StrictMode fires the first `hello` twice, overlapping in `core_for_label`.
/// Without this lock both calls pass the empty-registry check, spawn a core, and the
/// later `start_slot` kills the earlier one — the live call then writes to a closed pipe.
static START_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

fn registry() -> Result<std::sync::MutexGuard<'static, Registry>, String> {
    REGISTRY
        .lock()
        .map_err(|_| "core lock poisoned".to_string())
}

/// Same folder reuses the process. A shared process is not retargeted to a
/// different folder while another window still has it.
fn reuse_current(current_root: Option<&str>, target: &str, windows: usize) -> bool {
    match current_root {
        None => true,
        Some(root) if root == target => true,
        Some(_) => windows <= 1,
    }
}

fn normalize_key(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let stripped = if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.into_owned()
    };
    #[cfg(windows)]
    {
        stripped.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        stripped
    }
}

fn workspace_key(path: &str) -> Result<String, String> {
    let canon = std::fs::canonicalize(path).map_err(|e| format!("cannot open {path}: {e}"))?;
    if !canon.is_dir() {
        return Err(format!("{path} is not a directory"));
    }
    Ok(normalize_key(&canon))
}

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "gade-core.exe"
    } else {
        "gade-core"
    }
}

fn locate_core() -> Result<PathBuf, String> {
    let mut tried: Vec<String> = Vec::new();

    if let Ok(explicit) = std::env::var("GADE_CORE_BIN") {
        let path = PathBuf::from(explicit);
        if path.is_file() {
            return Ok(path);
        }
        tried.push(path.display().to_string());
    }

    // A copy next to gade-desktop.exe can be older than `cargo build -p gade-core`.
    // Use whichever file was written last so tauri dev does not keep a stale core.
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(exe_name()));
        }
    }
    for profile in ["debug", "release"] {
        candidates.push(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../../target")
                .join(profile)
                .join(exe_name()),
        );
    }
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for candidate in candidates {
        match candidate.metadata() {
            Ok(meta) if meta.is_file() => {
                let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                let newer = match &best {
                    None => true,
                    Some((at, _)) => modified > *at,
                };
                if newer {
                    best = Some((modified, candidate));
                }
            }
            _ => tried.push(candidate.display().to_string()),
        }
    }
    if let Some((_, path)) = best {
        return Ok(path);
    }

    Err(format!(
        "gade-core was not found. Build it with `cargo build -p gade-core`, or set GADE_CORE_BIN. Tried: {}",
        tried.join(", ")
    ))
}

fn core_dead_response() -> Value {
    json!({
        "id": 0,
        "ok": false,
        "error": { "code": "CORE_DEAD", "message": "gade-core disconnected" }
    })
}

fn disconnect_event() -> Value {
    json!({
        "schema": 1,
        "id": "core-disconnected",
        "seq": 0,
        "ts": 0,
        "session": "",
        "project": "",
        "type": "core.disconnected",
        "payload": { "offer_resume": true }
    })
}

struct Spawned {
    core: Core,
    reader: gade_platform::PipeStream,
    pending: Arc<Mutex<HashMap<u64, Pending>>>,
    pipe_name: String,
}

fn spawn_process() -> Result<Spawned, String> {
    let path = locate_core().map_err(|e| {
        log(&format!("core not found: {e}"));
        e
    })?;
    let pipe_name = format!(
        r"\\.\pipe\gade-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    log(&format!(
        "starting core at {} on {pipe_name}",
        path.display()
    ));
    let mut child = Command::new(&path)
        .arg("--pipe")
        .arg(&pipe_name)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|e| format!("cannot start {}: {e}", path.display()))?;

    let mut stream = None;
    for _ in 0..100 {
        match gade_platform::PipeStream::connect(&pipe_name) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(_) => thread::sleep(std::time::Duration::from_millis(30)),
        }
    }
    let stream = stream.ok_or_else(|| {
        let _ = child.kill();
        "timed out waiting for gade-core named pipe".to_string()
    })?;
    let reader = stream
        .try_clone()
        .map_err(|e| format!("pipe clone failed: {e}"))?;
    let pending: Arc<Mutex<HashMap<u64, Pending>>> = Arc::new(Mutex::new(HashMap::new()));
    let core = Core {
        child,
        writer: Mutex::new(stream),
        next_id: 1,
        pending: Arc::clone(&pending),
        pipe_name: pipe_name.clone(),
    };
    Ok(Spawned {
        core,
        reader,
        pending,
        pipe_name,
    })
}

fn spawn_reader(
    app: &AppHandle,
    slot: &Arc<Slot>,
    stream: gade_platform::PipeStream,
    pending: Arc<Mutex<HashMap<u64, Pending>>>,
    pipe_name: String,
) {
    let weak = Arc::downgrade(slot);
    let app = app.clone();
    thread::spawn(move || reader_loop(stream, pending, weak, app, pipe_name));
}

fn slot_dead(slot: &Slot) -> bool {
    if slot.shared.dead.load(Ordering::SeqCst) {
        return true;
    }
    let exited = slot
        .core
        .lock()
        .map(|mut core| core.child.try_wait().ok().flatten().is_some())
        .unwrap_or(true);
    if exited {
        slot.shared.dead.store(true, Ordering::SeqCst);
    }
    exited
}

fn kill_slot(slot: &Slot) {
    slot.shared.dead.store(true, Ordering::SeqCst);
    if let Ok(mut core) = slot.core.lock() {
        let _ = core.child.kill();
        let _ = core.child.wait();
    }
}

fn fanout(app: &AppHandle, slot: &Slot, value: Value) {
    let labels: Vec<String> = slot
        .shared
        .windows
        .lock()
        .map(|w| w.iter().cloned().collect())
        .unwrap_or_default();
    for label in labels {
        let _ = app.emit_to(&label, "core-event", value.clone());
    }
}

/// Remove `label` from its current slot. The returned slot has no windows left
/// and should be killed after the registry lock is released.
fn detach_label_locked(reg: &mut Registry, label: &str) -> Option<Arc<Slot>> {
    let prev = reg.by_label.remove(label)?;
    let empty = prev
        .shared
        .windows
        .lock()
        .map(|mut windows| {
            windows.remove(label);
            windows.is_empty()
        })
        .unwrap_or(true);
    if !empty {
        return None;
    }
    if let Some(root) = prev.shared.root.lock().ok().and_then(|r| r.clone()) {
        if reg
            .by_root
            .get(&root)
            .is_some_and(|s| Arc::ptr_eq(s, &prev))
        {
            reg.by_root.remove(&root);
        }
    }
    Some(prev)
}

fn move_label(label: &str, target: &Arc<Slot>) -> Result<(), String> {
    let doomed = {
        let mut reg = registry()?;
        if reg
            .by_label
            .get(label)
            .is_some_and(|slot| Arc::ptr_eq(slot, target))
        {
            target
                .shared
                .windows
                .lock()
                .map_err(|_| "window lock poisoned".to_string())?
                .insert(label.to_string());
            return Ok(());
        }
        let doomed = detach_label_locked(&mut reg, label);
        target
            .shared
            .windows
            .lock()
            .map_err(|_| "window lock poisoned".to_string())?
            .insert(label.to_string());
        reg.by_label.insert(label.to_string(), Arc::clone(target));
        doomed
    };
    if let Some(slot) = doomed {
        log("last window left a core; stopping it");
        kill_slot(&slot);
    }
    Ok(())
}

fn detach_window(label: &str) {
    let doomed = registry()
        .ok()
        .and_then(|mut reg| detach_label_locked(&mut reg, label));
    if let Some(slot) = doomed {
        log(&format!("window {label} closed; stopping its core"));
        kill_slot(&slot);
    }
}

fn start_slot(app: &AppHandle, label: &str) -> Result<Arc<Slot>, String> {
    let _start = START_LOCK
        .lock()
        .map_err(|_| "core start lock poisoned".to_string())?;
    if let Some(slot) = registry()?.by_label.get(label).cloned() {
        if !slot_dead(&slot) {
            log(&format!("reused live core for {label}"));
            return Ok(slot);
        }
    }
    let spawned = spawn_process()?;
    let slot = Arc::new(Slot {
        core: Mutex::new(spawned.core),
        shared: Shared {
            dead: AtomicBool::new(false),
            windows: Mutex::new(HashSet::from([label.to_string()])),
            root: Mutex::new(None),
        },
    });
    spawn_reader(
        app,
        &slot,
        spawned.reader,
        spawned.pending,
        spawned.pipe_name,
    );
    let doomed = {
        let mut reg = registry()?;
        let doomed = detach_label_locked(&mut reg, label);
        reg.by_label.insert(label.to_string(), Arc::clone(&slot));
        doomed
    };
    if let Some(old) = doomed {
        kill_slot(&old);
    }
    Ok(slot)
}

fn revive(app: &AppHandle, slot: &Arc<Slot>) -> Result<(), String> {
    let spawned = spawn_process()?;
    let mut guard = slot
        .core
        .lock()
        .map_err(|_| "core mutex poisoned".to_string())?;
    if let Ok(mut map) = guard.pending.lock() {
        for (_, pending) in map.drain() {
            let _ = pending.tx.send(core_dead_response());
        }
    }
    let old = std::mem::replace(&mut *guard, spawned.core);
    drop(old);
    slot.shared.dead.store(false, Ordering::SeqCst);
    spawn_reader(
        app,
        slot,
        spawned.reader,
        spawned.pending,
        spawned.pipe_name,
    );
    Ok(())
}

fn plan(label: &str, key: &str) -> Result<Plan, String> {
    let reg = registry()?;
    if let Some(existing) = reg.by_root.get(key).cloned() {
        if !slot_dead(&existing) {
            return Ok(Plan::Attach(existing));
        }
    }
    if let Some(current) = reg.by_label.get(label).cloned() {
        if !slot_dead(&current) {
            let root = current
                .shared
                .root
                .lock()
                .map_err(|_| "root lock poisoned".to_string())?
                .clone();
            let windows = current
                .shared
                .windows
                .lock()
                .map_err(|_| "window lock poisoned".to_string())?
                .len();
            if reuse_current(root.as_deref(), key, windows) {
                return Ok(Plan::Reuse(current));
            }
        }
    }
    Ok(Plan::Spawn)
}

fn live_owner(key: &str) -> Result<Option<Arc<Slot>>, String> {
    let existing = registry()?.by_root.get(key).cloned();
    Ok(existing.filter(|slot| !slot_dead(slot)))
}

/// Returns false when a live core already owns `key`.
fn reserve(slot: &Arc<Slot>, key: &str) -> Result<bool, String> {
    let mut reg = registry()?;
    if let Some(existing) = reg.by_root.get(key).cloned() {
        if !Arc::ptr_eq(&existing, slot) && !slot_dead(&existing) {
            return Ok(false);
        }
    }
    if let Some(old) = slot
        .shared
        .root
        .lock()
        .map_err(|_| "root lock poisoned".to_string())?
        .clone()
    {
        if old != key && reg.by_root.get(&old).is_some_and(|s| Arc::ptr_eq(s, slot)) {
            reg.by_root.remove(&old);
        }
    }
    *slot
        .shared
        .root
        .lock()
        .map_err(|_| "root lock poisoned".to_string())? = Some(key.to_string());
    reg.by_root.insert(key.to_string(), Arc::clone(slot));
    Ok(true)
}

fn slot_for_workspace(app: &AppHandle, label: &str, key: &str) -> Result<Arc<Slot>, String> {
    let slot = match plan(label, key)? {
        Plan::Attach(slot) => {
            log(&format!("{label} attached to existing core for {key}"));
            move_label(label, &slot)?;
            slot
        }
        Plan::Reuse(slot) => {
            if !reserve(&slot, key)? {
                let owner =
                    live_owner(key)?.ok_or_else(|| format!("core for {key} disappeared"))?;
                log(&format!("{label} attached to existing core for {key}"));
                move_label(label, &owner)?;
                return Ok(owner);
            }
            log(&format!("{label} claimed core for {key}"));
            slot
        }
        Plan::Spawn => {
            let slot = start_slot(app, label)?;
            if let Some(owner) = live_owner(key)? {
                if !Arc::ptr_eq(&owner, &slot) {
                    log(&format!("{label} attached to existing core for {key}"));
                    move_label(label, &owner)?;
                    return Ok(owner);
                }
            }
            if !reserve(&slot, key)? {
                let owner =
                    live_owner(key)?.ok_or_else(|| format!("core for {key} disappeared"))?;
                move_label(label, &owner)?;
                return Ok(owner);
            }
            log(&format!("{label} spawned core for {key}"));
            slot
        }
    };
    Ok(slot)
}

fn core_for_label(app: &AppHandle, label: &str) -> Result<Arc<Slot>, String> {
    let existing = registry()?.by_label.get(label).cloned();
    if let Some(slot) = existing {
        if slot_dead(&slot) {
            log(&format!("core for {label} exited; restarting in place"));
            revive(app, &slot)?;
        }
        return Ok(slot);
    }
    start_slot(app, label)
}

fn reader_loop(
    stream: gade_platform::PipeStream,
    pending: Arc<Mutex<HashMap<u64, Pending>>>,
    slot: Weak<Slot>,
    app: AppHandle,
    pipe_name: String,
) {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => {
                log("core pipe closed");
                break;
            }
            Ok(_) => {}
            Err(e) => {
                log(&format!("core read failed: {e}"));
                break;
            }
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let value: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                log(&format!("bad core line: {e}"));
                continue;
            }
        };
        if value.get("ok").is_some() {
            if let Some(id) = value.get("id").and_then(|v| v.as_u64()) {
                if let Ok(mut map) = pending.lock() {
                    if let Some(p) = map.remove(&id) {
                        let _ = p.tx.send(value);
                        continue;
                    }
                }
            }
        }
        if let Some(slot) = slot.upgrade() {
            fanout(&app, &slot, value);
        }
    }
    if let Ok(mut map) = pending.lock() {
        for (_, p) in map.drain() {
            let _ = p.tx.send(core_dead_response());
        }
    }
    if let Some(slot) = slot.upgrade() {
        let current = slot
            .core
            .lock()
            .map(|core| core.pipe_name.clone())
            .unwrap_or_default();
        if current == pipe_name {
            slot.shared.dead.store(true, Ordering::SeqCst);
            fanout(&app, &slot, disconnect_event());
        }
    }
}

impl Core {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next_id;
        self.next_id += 1;

        let (tx, rx) = mpsc::channel();
        self.pending
            .lock()
            .map_err(|_| "pending map poisoned".to_string())?
            .insert(id, Pending { tx });

        let mut request =
            serde_json::to_string(&json!({ "id": id, "method": method, "params": params }))
                .map_err(|e| e.to_string())?;
        request.push('\n');

        {
            let mut guard = self
                .writer
                .lock()
                .map_err(|_| "pipe lock poisoned".to_string())?;
            guard
                .write_all(request.as_bytes())
                .map_err(|e| format!("core write failed: {e}"))?;
            guard
                .flush()
                .map_err(|e| format!("core flush failed: {e}"))?;
        }

        rx.recv_timeout(std::time::Duration::from_secs(120))
            .map_err(|_| {
                let _ = self.pending.lock().map(|mut m| m.remove(&id));
                "core call timed out".to_string()
            })
    }
}

fn invoke(app: &AppHandle, slot: &Arc<Slot>, method: &str, params: Value) -> Result<Value, String> {
    let started = Instant::now();
    if slot_dead(slot) {
        revive(app, slot)?;
    }
    let mut core = slot
        .core
        .lock()
        .map_err(|_| "core mutex poisoned".to_string())?;
    match core.call(method, params) {
        Ok(response) => {
            if matches!(
                method,
                "workspace.open"
                    | "workspace.create"
                    | "providers.configure"
                    | "providers.set_default"
            ) {
                let ok = response
                    .get("ok")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                if ok {
                    log(&format!(
                        "{method} ok in {}ms",
                        started.elapsed().as_millis()
                    ));
                } else {
                    let code = response
                        .pointer("/error/code")
                        .and_then(|v| v.as_str())
                        .unwrap_or("ERROR");
                    let message = response
                        .pointer("/error/message")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
                    log(&format!(
                        "{method} {code}: {message} ({}ms)",
                        started.elapsed().as_millis()
                    ));
                }
            }
            Ok(response)
        }
        Err(e) => {
            log(&format!(
                "{method} failed after {}ms: {e}",
                started.elapsed().as_millis()
            ));
            slot.shared.dead.store(true, Ordering::SeqCst);
            Err(e)
        }
    }
}

fn call_workspace(
    app: AppHandle,
    label: String,
    method: &str,
    params: Value,
) -> Result<Value, String> {
    let path = params
        .get("path")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if path.is_empty() {
        return Err("missing path".into());
    }
    if method == "workspace.open" || Path::new(&path).exists() {
        let key = workspace_key(&path)?;
        let slot = slot_for_workspace(&app, &label, &key)?;
        return invoke(&app, &slot, method, params);
    }
    let slot = core_for_label(&app, &label)?;
    let response = invoke(&app, &slot, method, params)?;
    if response.get("ok").and_then(|v| v.as_bool()) == Some(true) {
        if let Some(root) = response.pointer("/result/root").and_then(|v| v.as_str()) {
            if let Ok(key) = workspace_key(root) {
                let _ = reserve(&slot, &key);
            }
        }
    }
    Ok(response)
}

fn call_blocking(
    app: AppHandle,
    label: String,
    method: &str,
    params: Value,
) -> Result<Value, String> {
    if method == "workspace.open" || method == "workspace.create" {
        return call_workspace(app, label, method, params);
    }
    let slot = core_for_label(&app, &label)?;
    invoke(&app, &slot, method, params)
}

#[tauri::command]
async fn core_call(
    app: AppHandle,
    window: Window,
    method: String,
    params: Option<Value>,
) -> Result<Value, String> {
    let params = params.unwrap_or_else(|| json!({}));
    let label = window.label().to_string();
    tauri::async_runtime::spawn_blocking(move || call_blocking(app, label, &method, params))
        .await
        .map_err(|e| format!("core task failed: {e}"))?
}

#[tauri::command]
fn core_status(window: Window) -> Value {
    let label = window.label().to_string();
    let Ok(reg) = registry() else {
        return json!({ "running": false, "error": "lock poisoned" });
    };
    let Some(slot) = reg.by_label.get(&label).cloned() else {
        return json!({ "running": false, "window": label });
    };
    drop(reg);
    let Ok(core) = slot.core.lock() else {
        return json!({ "running": false, "error": "lock poisoned" });
    };
    let root = slot.shared.root.lock().ok().and_then(|r| r.clone());
    let attached = slot.shared.windows.lock().map(|w| w.len()).unwrap_or(0);
    json!({
        "running": !slot.shared.dead.load(Ordering::SeqCst),
        "pid": core.child.id(),
        "transport": "pipe",
        "pipe": core.pipe_name,
        "window": label,
        "root": root,
        "attached_windows": attached,
    })
}

/// Replace the process inside the shared slot. Other windows stay attached.
#[tauri::command]
async fn core_restart(app: AppHandle, window: Window) -> Result<Value, String> {
    let label = window.label().to_string();
    tauri::async_runtime::spawn_blocking(move || {
        let slot = core_for_label(&app, &label)?;
        revive(&app, &slot)?;
        let core = slot
            .core
            .lock()
            .map_err(|_| "core mutex poisoned".to_string())?;
        let root = slot.shared.root.lock().ok().and_then(|r| r.clone());
        let attached = slot.shared.windows.lock().map(|w| w.len()).unwrap_or(0);
        Ok(json!({
            "running": true,
            "pid": core.child.id(),
            "pipe": core.pipe_name,
            "window": label,
            "root": root,
            "attached_windows": attached,
        }))
    })
    .await
    .map_err(|e| format!("core restart task failed: {e}"))?
}

/// Second workspace window. It attaches to the core for a folder that is already open.
#[tauri::command]
fn open_new_window(app: AppHandle) -> Result<String, String> {
    let label = format!(
        "ws-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    WebviewWindowBuilder::new(&app, &label, WebviewUrl::default())
        .title("GADE")
        .inner_size(1100.0, 720.0)
        .min_inner_size(900.0, 600.0)
        .build()
        .map_err(|e| e.to_string())?;
    Ok(label)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    log("window starting");
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            core_call,
            core_status,
            core_restart,
            open_new_window
        ])
        .on_window_event(|window, event| {
            if let WindowEvent::Destroyed = event {
                detach_window(window.label());
            }
        })
        .run(tauri::generate_context!())
        .expect("failed to start the GADE window");
}

#[cfg(test)]
mod tests {
    use super::{normalize_key, reuse_current};

    #[test]
    fn reuse_rule_keeps_one_writer_per_folder() {
        assert!(reuse_current(None, "d:\\proj", 1));
        assert!(reuse_current(Some("d:\\proj"), "d:\\proj", 2));
        assert!(reuse_current(Some("d:\\other"), "d:\\proj", 1));
        assert!(!reuse_current(Some("d:\\other"), "d:\\proj", 2));
    }

    #[test]
    fn normalize_key_drops_verbatim_prefix() {
        let dir = std::env::temp_dir().join(format!("gade-key-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let canon = std::fs::canonicalize(&dir).unwrap();
        let key = normalize_key(&canon);
        assert!(!key.starts_with(r"\\?\"));
        #[cfg(windows)]
        assert_eq!(key, key.to_ascii_lowercase());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
