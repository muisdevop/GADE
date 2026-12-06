//! Tool surface for the agent (M4). Exec is gated by mode + approval.

use gade_platform::content_hash;
use gade_platform::job::Job;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub const EXEC_TIMEOUT_SECS: u64 = 30;
pub const EXEC_OUTPUT_CEILING: usize = 256 * 1024;
pub const DIRECT_ACK: &str = "I understand commands run unsandboxed";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Risk {
    R1,
    R2,
    R3,
    R4,
    R5,
}

impl Risk {
    pub fn as_str(self) -> &'static str {
        match self {
            Risk::R1 => "R1",
            Risk::R2 => "R2",
            Risk::R3 => "R3",
            Risk::R4 => "R4",
            Risk::R5 => "R5",
        }
    }
}

pub fn catalog() -> Value {
    json!([
        {"name": "read_file", "risk": "R1", "desc": "Read a workspace file"},
        {"name": "list_dir", "risk": "R1", "desc": "List a directory"},
        {"name": "search", "risk": "R1", "desc": "Search the workspace"},
        {"name": "propose_edit", "risk": "R1", "desc": "Propose or apply a file edit (mode-dependent)"},
        {"name": "exec", "risk": "R2", "desc": "Run a command in the workspace (Direct tier)"},
        {"name": "git_status", "risk": "R2", "desc": "Structured git status"},
        {"name": "git_diff", "risk": "R2", "desc": "Structured git diff"},
        {"name": "memory_get", "risk": "R1", "desc": "Read project memory (.gade/memory.md)"},
        {"name": "computer_screenshot", "risk": "R2", "desc": "Capture the primary screen into .gade/computer"},
        {"name": "computer_click", "risk": "R2", "desc": "Left-click a point on the primary screen"},
        {"name": "computer_type", "risk": "R2", "desc": "Type text into the focused window"},
        {"name": "computer_key", "risk": "R2", "desc": "Press one allowlisted key"},
    ])
}

pub fn tool_risk(name: &str) -> Option<Risk> {
    match name {
        "read_file" | "list_dir" | "search" | "propose_edit" | "memory_get" => Some(Risk::R1),
        "exec" | "git_status" | "git_diff" | "computer_screenshot" | "computer_click"
        | "computer_type" | "computer_key" => Some(Risk::R2),
        _ => None,
    }
}

/// Policy: Chat denies R2+; Review/Semi ask for R2; Full allows R2.
pub fn decision_for(mode: &str, risk: Risk) -> &'static str {
    match (mode, risk) {
        ("chat", Risk::R1) => "allow",
        ("chat", _) => "deny",
        ("review" | "semi", Risk::R1) => "allow",
        ("review" | "semi", Risk::R2 | Risk::R3) => "ask",
        ("review" | "semi", _) => "ask",
        ("full", Risk::R4 | Risk::R5) => "ask",
        ("full", _) => "allow",
        _ => "deny",
    }
}

pub fn action_hash(tool: &str, payload: &Value) -> String {
    let raw = format!("{tool}:{payload}");
    content_hash(raw.as_bytes())
}

fn scrubbed_env() -> HashMap<String, String> {
    let mut env = HashMap::new();
    for key in [
        "PATH",
        "PATHEXT",
        "SystemRoot",
        "SYSTEMROOT",
        "COMSPEC",
        "TEMP",
        "TMP",
        "TMPDIR",
        "HOME",
        "USERPROFILE",
        "USERNAME",
        "USER",
        "LANG",
        "LC_ALL",
        "TERM",
        "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE",
        "OS",
        "HOMEDRIVE",
        "HOMEPATH",
    ] {
        if let Ok(v) = std::env::var(key) {
            env.insert(key.to_string(), v);
        }
    }
    env
}

pub fn run_exec(cwd: &std::path::Path, command: &str) -> Result<Value, String> {
    run_exec_timed(cwd, command, EXEC_TIMEOUT_SECS, None)
}

pub fn run_exec_timed(
    cwd: &std::path::Path,
    command: &str,
    timeout_secs: u64,
    cancel: Option<&AtomicBool>,
) -> Result<Value, String> {
    let timeout_secs = timeout_secs.clamp(1, EXEC_TIMEOUT_SECS);
    let env = scrubbed_env();
    let job = Job::create().ok();
    let mut child = if cfg!(windows) {
        Command::new("cmd")
            .args(["/C", command])
            .current_dir(cwd)
            .env_clear()
            .envs(&env)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?
    } else {
        Command::new("sh")
            .args(["-c", command])
            .current_dir(cwd)
            .env_clear()
            .envs(&env)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?
    };

    let tree_kill = if let Some(ref job) = job {
        match job.assign_pid(child.id()) {
            Ok(()) => true,
            Err(_) => false,
        }
    } else {
        false
    };

    let start = Instant::now();
    let timeout = Duration::from_secs(timeout_secs);
    loop {
        if cancel.is_some_and(|c| c.load(Ordering::SeqCst)) {
            drop(job);
            let _ = child.kill();
            let _ = child.wait();
            return Ok(json!({
                "exit_code": null,
                "stdout": "",
                "stderr": "killed: agent paused/cancelled",
                "stdout_truncated": false,
                "stderr_truncated": false,
                "timed_out": false,
                "cancelled": true,
                "tier": "direct",
                "tree_kill": tree_kill,
                "duration_ms": start.elapsed().as_millis(),
            }));
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut stdout = Vec::new();
                let mut stderr = Vec::new();
                if let Some(mut out) = child.stdout.take() {
                    let _ = out.read_to_end(&mut stdout);
                }
                if let Some(mut err) = child.stderr.take() {
                    let _ = err.read_to_end(&mut stderr);
                }
                let stdout_truncated = stdout.len() > EXEC_OUTPUT_CEILING;
                let stderr_truncated = stderr.len() > EXEC_OUTPUT_CEILING;
                if stdout_truncated {
                    stdout.truncate(EXEC_OUTPUT_CEILING);
                }
                if stderr_truncated {
                    stderr.truncate(EXEC_OUTPUT_CEILING);
                }
                // Keep job alive until after wait so children stay attributed; then drop kills leftovers.
                drop(job);
                return Ok(json!({
                    "exit_code": status.code(),
                    "stdout": String::from_utf8_lossy(&stdout),
                    "stderr": String::from_utf8_lossy(&stderr),
                    "stdout_truncated": stdout_truncated,
                    "stderr_truncated": stderr_truncated,
                    "timed_out": false,
                    "cancelled": false,
                    "tier": "direct",
                    "tree_kill": tree_kill,
                    "duration_ms": start.elapsed().as_millis(),
                }));
            }
            Ok(None) => {
                if start.elapsed() > timeout {
                    // Dropping the Job with KILL_ON_JOB_CLOSE terminates the process tree.
                    drop(job);
                    let _ = child.kill();
                    let _ = child.wait();
                    return Ok(json!({
                        "exit_code": null,
                        "stdout": "",
                        "stderr": "killed: exceeded timeout",
                        "stdout_truncated": false,
                        "stderr_truncated": false,
                        "timed_out": true,
                        "cancelled": false,
                        "tier": "direct",
                        "tree_kill": tree_kill,
                        "duration_ms": start.elapsed().as_millis(),
                    }));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn cancel_stops_exec_within_one_second() {
        let flag = Arc::new(AtomicBool::new(false));
        let flag2 = Arc::clone(&flag);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            flag2.store(true, Ordering::SeqCst);
        });
        let start = Instant::now();
        let cwd = std::env::temp_dir();
        let cmd = if cfg!(windows) {
            "ping -n 30 127.0.0.1 >nul"
        } else {
            "sleep 30"
        };
        let r = run_exec_timed(&cwd, cmd, 30, Some(&flag)).expect("exec");
        assert!(r["cancelled"].as_bool().unwrap_or(false), "{r}");
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "pause took {:?}",
            start.elapsed()
        );
    }
}
