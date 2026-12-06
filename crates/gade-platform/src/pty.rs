//! Real PTY (ConPTY on Windows) via `portable-pty` (FR-EXEC-001).

use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use serde_json::{json, Value};
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const PTY_TIMEOUT_SECS: u64 = 30;
pub const PTY_OUTPUT_CEILING: usize = 256 * 1024;

/// Run a one-shot command in a PTY with timeout and output ceiling.
pub fn run_command(cwd: &Path, command: &str) -> Result<Value, String> {
    let pty_system = native_pty_system();
    let pair = pty_system
        .openpty(PtySize {
            rows: 24,
            cols: 120,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| format!("openpty: {e}"))?;

    let mut cmd = if cfg!(windows) {
        let mut c = CommandBuilder::new("cmd.exe");
        c.arg("/C");
        c.arg(command);
        c
    } else {
        let mut c = CommandBuilder::new("/bin/sh");
        c.arg("-c");
        c.arg(command);
        c
    };
    cmd.cwd(cwd);
    for key in [
        "PATH",
        "SystemRoot",
        "SYSTEMROOT",
        "COMSPEC",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "HOME",
        "PATHEXT",
    ] {
        if let Ok(v) = std::env::var(key) {
            cmd.env(key, v);
        }
    }

    let mut child = pair
        .slave
        .spawn_command(cmd)
        .map_err(|e| format!("pty spawn: {e}"))?;
    drop(pair.slave);

    let mut reader = pair
        .master
        .try_clone_reader()
        .map_err(|e| format!("pty reader: {e}"))?;
    let acc = Arc::new(Mutex::new(Vec::<u8>::new()));
    let acc_reader = Arc::clone(&acc);
    let reader_thread = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    let mut lock = acc_reader.lock().unwrap_or_else(|e| e.into_inner());
                    if lock.len() >= PTY_OUTPUT_CEILING {
                        break;
                    }
                    let room = PTY_OUTPUT_CEILING - lock.len();
                    lock.extend_from_slice(&buf[..n.min(room)]);
                }
                Err(_) => break,
            }
        }
    });

    let start = Instant::now();
    let timeout = Duration::from_secs(PTY_TIMEOUT_SECS);
    let (timed_out, exit_code) = loop {
        match child.try_wait() {
            Ok(Some(status)) => break (false, Some(status.exit_code() as i32)),
            Ok(None) => {
                if start.elapsed() > timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    break (true, None);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(format!("pty wait: {e}")),
        }
    };

    // Give the reader a moment to drain after process exit.
    std::thread::sleep(Duration::from_millis(80));
    drop(pair.master);
    let _ = reader_thread.join();

    let output = acc.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let truncated = output.len() >= PTY_OUTPUT_CEILING;
    Ok(json!({
        "exit_code": exit_code,
        "stdout": String::from_utf8_lossy(&output),
        "stderr": if timed_out { "killed: exceeded timeout" } else { "" },
        "stdout_truncated": truncated,
        "stderr_truncated": false,
        "timed_out": timed_out,
        "tier": "direct",
        "pty": true,
        "duration_ms": start.elapsed().as_millis(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env::temp_dir;

    #[test]
    fn pty_echo_captures_output() {
        let cwd = temp_dir();
        let out = run_command(&cwd, "echo pty-hello").expect("pty");
        assert_eq!(out["pty"], true);
        assert_eq!(out["timed_out"], false);
        let stdout = out["stdout"].as_str().unwrap().to_lowercase();
        assert!(
            stdout.contains("pty-hello"),
            "unexpected stdout: {stdout:?}"
        );
    }
}
