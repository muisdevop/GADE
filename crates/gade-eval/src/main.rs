//! Headless harness (FR-EVAL-001/002). Drives `gade-core` over stdio JSON-RPC.
//!
//! `--engine stub` applies each task's oracle and grades it, so CI can require a
//! weighted score of at least 0.50 with no network. `--engine qwencloud` sends the
//! task prompt to the configured `provider-qwencloud` secret and grades the reply
//! with the same formula. The API key is never written to the results file.

mod score;

use score::{
    bootstrap_ci95, category_means, diff_minimality, unattended_rate, weighted_score, TaskScore,
};
use serde_json::{json, Value};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};

fn main() {
    let mut engine = "stub".to_string();
    let mut corpus = default_corpus();
    let mut out = PathBuf::from("target/r02-results.json");
    let mut limit: Option<usize> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--engine" => engine = args.next().unwrap_or_else(|| die("missing --engine value")),
            "--corpus" => {
                corpus = PathBuf::from(args.next().unwrap_or_else(|| die("missing --corpus")))
            }
            "--out" => out = PathBuf::from(args.next().unwrap_or_else(|| die("missing --out"))),
            "--limit" => {
                let raw = args.next().unwrap_or_else(|| die("missing --limit"));
                limit = Some(
                    raw.parse()
                        .unwrap_or_else(|_| die("limit must be a number")),
                );
            }
            "--help" => {
                println!(
                    "gade-eval --engine stub|qwencloud [--corpus dir] [--out file] [--limit N]"
                );
                return;
            }
            other => die(&format!("unknown argument {other}")),
        }
    }
    if engine != "stub" && engine != "qwencloud" {
        die("engine must be stub or qwencloud");
    }

    let key = if engine == "qwencloud" {
        qwen_key()
    } else {
        None
    };
    if engine == "qwencloud" && key.is_none() {
        let body = json!({
            "engine": "qwencloud",
            "score_kind": null,
            "skipped": true,
            "reason": qwen_skip_reason(),
            "weighted_score": null,
            "ci95": null,
            "unattended_completion_rate": null,
            "harness_oracle": null,
            "agent": null,
            "tasks": [],
        });
        write_results(&out, &body);
        std::process::exit(3);
    }

    let weights = load_weights(&corpus.join("categories.json"));
    let mut tasks = load_tasks(&corpus.join("tasks"));
    tasks.sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    if let Some(n) = limit {
        tasks.truncate(n);
    }
    if tasks.is_empty() {
        die("corpus has no tasks");
    }

    let data_dir =
        std::env::temp_dir().join(format!("gade-eval-{}-{}", std::process::id(), engine));
    let _ = fs::remove_dir_all(&data_dir);
    fs::create_dir_all(&data_dir).unwrap_or_else(|e| die(&e.to_string()));
    let mut core = Core::spawn(&data_dir).unwrap_or_else(|e| die(&e));

    if engine == "qwencloud" {
        let key = key.unwrap_or_default();
        if let Err(err) = configure_qwen(&mut core, &key) {
            eprintln!("gade-eval: {}", redact_owned(&err, &key));
            die("failed to configure qwencloud provider");
        }
    }

    let mut scored = Vec::new();
    for task in &tasks {
        let id = task["id"].as_str().unwrap_or("task");
        let result = run_task(&mut core, &corpus, task, &engine);
        match result {
            Ok(score) => scored.push(score),
            Err(err) => {
                eprintln!("gade-eval: {id} failed: {err}");
                scored.push(TaskScore {
                    id: id.to_string(),
                    category: task["category"].as_str().unwrap_or("").to_string(),
                    tests_passed_ratio: 0.0,
                    diff_minimality: 0.0,
                    human_review: 0.0,
                    unattended: false,
                });
            }
        }
    }
    drop(core);

    let means = category_means(&scored, &weights);
    let point = weighted_score(&means);
    let (lo, hi) = bootstrap_ci95(&scored, &weights, 1000);
    let rate = unattended_rate(&scored);
    let task_rows: Vec<Value> = scored
        .iter()
        .map(|t| {
            json!({
                "id": t.id,
                "category": t.category,
                "score": round4(t.score()),
                "tests_passed_ratio": round4(t.tests_passed_ratio),
                "diff_minimality": round4(t.diff_minimality),
                "human_review": round4(t.human_review),
                "unattended": t.unattended,
            })
        })
        .collect();
    let score_block = json!({
        "weighted_score": round4(point),
        "ci95": [round4(lo), round4(hi)],
        "unattended_completion_rate": round4(rate),
        "tasks_total": scored.len(),
    });
    // The stub engine applies each task's gold patch and grades that. Its
    // weighted_score is harness_oracle, not a measure of a live agent.
    let (score_kind, note, harness_oracle, agent_score) = if engine == "stub" {
        (
            "harness_oracle",
            "stub weighted_score grades the gold-patch harness only. It is not agent competence. The >= 0.50 gate checks the grader.",
            Some(score_block.clone()),
            None,
        )
    } else {
        (
            "agent",
            "agent weighted_score is the live model on this run. It is not the harness oracle. The stub >= 0.50 gate does not apply to this number.",
            None,
            Some(score_block),
        )
    };
    let body = json!({
        "engine": engine,
        "score_kind": score_kind,
        "note": note,
        "skipped": false,
        "tasks_total": scored.len(),
        "weighted_score": round4(point),
        "ci95": [round4(lo), round4(hi)],
        "unattended_completion_rate": round4(rate),
        "harness_oracle": harness_oracle,
        "agent": agent_score,
        "category_means": means.iter().map(|(c, w, m)| json!({"category": c, "weight": w, "mean": round4(*m)})).collect::<Vec<_>>(),
        "tasks": task_rows,
    });
    write_results(&out, &body);
    println!(
        "gade-eval {engine}: weighted {point:.3} ci95 [{lo:.3}, {hi:.3}] unattended {rate:.3} tasks {}",
        scored.len()
    );
}

fn run_task(
    core: &mut Core,
    corpus: &Path,
    task: &Value,
    engine: &str,
) -> Result<TaskScore, String> {
    let id = task["id"].as_str().unwrap_or("task").to_string();
    let category = task["category"].as_str().unwrap_or("").to_string();
    let fixture = task["fixture"].as_str().unwrap_or("");
    let work = std::env::temp_dir().join(format!("gade-eval-task-{}-{}", std::process::id(), id));
    let _ = fs::remove_dir_all(&work);
    copy_dir(&corpus.join("fixtures").join(fixture), &work)?;
    let root = work.to_string_lossy().replace('\\', "/");
    core.rpc("workspace.open", json!({ "path": root }))?;

    let checks = task["checks"].as_array().cloned().unwrap_or_default();
    let writes = task["oracle"]["writes"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let expected: Vec<String> = writes
        .iter()
        .filter_map(|w| w["path"].as_str().map(str::to_string))
        .collect();

    let (answer, actual) = if engine == "stub" {
        for write in &writes {
            let path = write["path"].as_str().unwrap_or("");
            let content = write["content"].as_str().unwrap_or("");
            core.rpc("file.write", json!({ "path": path, "content": content }))?;
        }
        let answer = task["oracle"]["answer"].as_str().unwrap_or("").to_string();
        (answer, expected.clone())
    } else {
        let before = snapshot_files(&work);
        let prompt = task["prompt"].as_str().unwrap_or("");
        let sent = core.rpc(
            "agent.send",
            json!({ "text": prompt, "provider": "qwencloud" }),
        )?;
        let answer = sent["reply"].as_str().unwrap_or("").to_string();
        let after = snapshot_files(&work);
        let mut changed = Vec::new();
        for (path, hash) in &after {
            if before.get(path) != Some(hash) {
                changed.push(path.clone());
            }
        }
        (answer, changed)
    };

    let mut passed = 0usize;
    let mut total = 0usize;
    for check in &checks {
        total += 1;
        let kind = check["kind"].as_str().unwrap_or("");
        let text = check["text"].as_str().unwrap_or("");
        let ok = match kind {
            "file_contains" => {
                let path = check["path"].as_str().unwrap_or("");
                fs::read_to_string(work.join(path))
                    .map(|body| body.contains(text))
                    .unwrap_or(false)
            }
            "answer_contains" => answer.to_lowercase().contains(&text.to_lowercase()),
            _ => false,
        };
        if ok {
            passed += 1;
        }
    }
    let tests = if total == 0 {
        1.0
    } else {
        passed as f64 / total as f64
    };
    let minimality = diff_minimality(&expected, &actual);
    Ok(TaskScore {
        id,
        category,
        tests_passed_ratio: tests,
        diff_minimality: minimality,
        human_review: tests,
        unattended: true,
    })
}

fn configure_qwen(core: &mut Core, key: &str) -> Result<(), String> {
    core.rpc(
        "providers.configure",
        json!({
            "id": "qwencloud",
            "family": "openai",
            "endpoint": "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1",
            "model": "qwen3.7-plus",
            "api_key": key,
            "secret_name": "provider-qwencloud",
        }),
    )?;
    core.rpc("providers.set_default", json!({ "id": "qwencloud" }))?;
    Ok(())
}

fn qwen_skip_reason() -> String {
    let stored = std::env::var("GADE_QWEN_API_KEY")
        .ok()
        .map(|key| key.trim().to_string())
        .filter(|key| !key.is_empty())
        .or_else(|| {
            gade_platform::secrets::get("provider-qwencloud")
                .ok()
                .flatten()
        });
    match stored {
        Some(key) if gade_platform::secrets::looks_like_error_secret(&key) => {
            let fault = gade_platform::secrets::key_fault(&key).unwrap_or("error text");
            format!(
                "stored Qwen key looks like an error ({fault}). Clear it in the desktop window and paste the real Token Plan key."
            )
        }
        _ => "secret provider-qwencloud is not set".into(),
    }
}

fn qwen_key() -> Option<String> {
    if let Ok(key) = std::env::var("GADE_QWEN_API_KEY") {
        let key = key.trim().to_string();
        if !key.is_empty() && !gade_platform::secrets::looks_like_error_secret(&key) {
            return Some(key);
        }
    }
    gade_platform::secrets::get("provider-qwencloud")
        .ok()
        .flatten()
        .filter(|k| !k.trim().is_empty() && !gade_platform::secrets::looks_like_error_secret(k))
}

fn redact_owned(err: &str, key: &str) -> String {
    if key.is_empty() {
        err.to_string()
    } else {
        err.replace(key, "***")
    }
}

struct Core {
    child: Child,
    stdin: ChildStdin,
    reader: BufReader<std::process::ChildStdout>,
    next: u64,
}

impl Core {
    fn spawn(data_dir: &Path) -> Result<Self, String> {
        let bin = core_bin();
        let mut child = Command::new(&bin)
            .env("GADE_DATA_DIR", data_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("spawn {}: {e}", bin.display()))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        Ok(Self {
            child,
            stdin,
            reader: BufReader::new(stdout),
            next: 1,
        })
    }

    fn rpc(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next;
        self.next += 1;
        let line = serde_json::to_string(&json!({ "id": id, "method": method, "params": params }))
            .map_err(|e| e.to_string())?;
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|_| self.stdin.write_all(b"\n"))
            .and_then(|_| self.stdin.flush())
            .map_err(|e| format!("core write: {e}"))?;
        loop {
            let mut buf = String::new();
            let n = self
                .reader
                .read_line(&mut buf)
                .map_err(|e| format!("core read: {e}"))?;
            if n == 0 {
                return Err("gade-core closed the pipe".into());
            }
            let msg: Value =
                serde_json::from_str(buf.trim()).map_err(|e| format!("bad core line: {e}"))?;
            if msg.get("ok").is_some() && msg.get("id").and_then(|v| v.as_u64()) == Some(id) {
                if msg["ok"].as_bool() == Some(true) {
                    return Ok(msg["result"].clone());
                }
                let message = msg["error"]["message"].as_str().unwrap_or("rpc failed");
                return Err(message.to_string());
            }
        }
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn core_bin() -> PathBuf {
    if let Ok(explicit) = std::env::var("GADE_CORE_BIN") {
        return PathBuf::from(explicit);
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let name = if cfg!(windows) {
        "gade-core.exe"
    } else {
        "gade-core"
    };
    let debug = root.join("target/debug").join(name);
    if debug.is_file() {
        debug
    } else {
        root.join("target/release").join(name)
    }
}

fn default_corpus() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../corpus")
}

fn load_weights(path: &Path) -> Vec<(String, f64)> {
    let text = fs::read_to_string(path).unwrap_or_else(|e| die(&format!("weights: {e}")));
    let value: Value = serde_json::from_str(&text).unwrap_or_else(|e| die(&e.to_string()));
    let mut weights = Vec::new();
    if let Some(obj) = value.as_object() {
        for (k, v) in obj {
            weights.push((k.clone(), v.as_f64().unwrap_or(0.0)));
        }
    }
    weights
}

fn load_tasks(dir: &Path) -> Vec<Value> {
    let mut tasks = Vec::new();
    let entries = fs::read_dir(dir).unwrap_or_else(|e| die(&format!("tasks: {e}")));
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let text = fs::read_to_string(&path).unwrap_or_else(|e| die(&e.to_string()));
        let value: Value = serde_json::from_str(&text)
            .unwrap_or_else(|e| die(&format!("{}: {e}", path.display())));
        tasks.push(value);
    }
    tasks
}

fn copy_dir(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(src).map_err(|e| format!("read {}: {e}", src.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let to = dst.join(entry.file_name());
        let ty = entry.file_type().map_err(|e| e.to_string())?;
        if ty.is_dir() {
            copy_dir(&entry.path(), &to)?;
        } else {
            fs::copy(entry.path(), &to).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn snapshot_files(root: &Path) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    walk_files(root, root, &mut out);
    out
}

fn walk_files(root: &Path, dir: &Path, out: &mut std::collections::HashMap<String, String>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name == ".git" || name == "target" {
            continue;
        }
        if path.is_dir() {
            walk_files(root, &path, out);
        } else if let Ok(bytes) = fs::read(&path) {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            out.insert(rel, gade_platform::content_hash(&bytes));
        }
    }
}

fn write_results(path: &Path, body: &Value) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let text = serde_json::to_string_pretty(body).unwrap_or_else(|_| "{}".into());
    fs::write(path, text).unwrap_or_else(|e| die(&format!("write results: {e}")));
}

fn round4(n: f64) -> f64 {
    (n * 10_000.0).round() / 10_000.0
}

fn die(message: &str) -> ! {
    eprintln!("gade-eval: {message}");
    std::process::exit(1);
}
