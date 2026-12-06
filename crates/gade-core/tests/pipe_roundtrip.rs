//! Windows named-pipe round-trip. Flush must return, and workspace.open must
//! answer before a second call (the watcher and index stay off this thread).

#![cfg(windows)]

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

struct Kill(Option<Child>);

impl Drop for Kill {
    fn drop(&mut self) {
        if let Some(child) = self.0.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn expect_line(rx: &mpsc::Receiver<String>, what: &str) -> Value {
    let line = rx.recv_timeout(Duration::from_secs(5)).unwrap_or_else(|_| {
        panic!("{what} timed out — pipe flush or the RPC thread is stuck");
    });
    serde_json::from_str(&line).unwrap_or_else(|e| panic!("{what} bad json: {e}: {line}"))
}

#[test]
fn pipe_open_and_save_return() {
    let exe = env!("CARGO_BIN_EXE_gade-core");
    let name = format!(
        r"\\.\pipe\gade-test-{}-{}",
        std::process::id(),
        ulid::Ulid::new()
    );
    let data = std::env::temp_dir().join(format!("gade-pipe-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    let workspace = data.join("ws");
    std::fs::create_dir_all(workspace.join("src")).unwrap();
    std::fs::write(workspace.join("src/main.rs"), "fn main() {}\n").unwrap();

    let child = Command::new(exe)
        .arg("--pipe")
        .arg(&name)
        .env("GADE_DATA_DIR", &data)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("spawn gade-core");
    let _kill = Kill(Some(child));

    let mut stream = None;
    for _ in 0..50 {
        match gade_platform::PipeStream::connect(&name) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
    let stream = stream.expect("connect to named pipe");
    let reader_stream = stream.try_clone().expect("clone pipe");
    let (tx, rx) = mpsc::channel::<String>();
    thread::spawn(move || {
        let mut reader = BufReader::new(reader_stream);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if tx.send(line.trim().to_string()).is_err() {
                        break;
                    }
                }
            }
        }
    });

    let rpc = |id: u64, method: &str, params: Value| -> Value {
        let line = json!({ "id": id, "method": method, "params": params }).to_string();
        let (done_tx, done_rx) = mpsc::channel();
        let mut writer = stream.try_clone().expect("clone writer");
        thread::spawn(move || {
            let result = (|| {
                writer.write_all(line.as_bytes())?;
                writer.write_all(b"\n")?;
                writer.flush()?;
                Ok::<(), std::io::Error>(())
            })();
            let _ = done_tx.send(result);
        });
        done_rx
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|_| panic!("{method} flush timed out"))
            .unwrap_or_else(|e| panic!("{method} write failed: {e}"));
        // workspace.opened and index.ready are pushed on the same pipe.
        loop {
            let value = expect_line(&rx, method);
            if value.get("ok").is_none() {
                continue;
            }
            assert_eq!(value["id"], id, "{method} id: {value}");
            return value;
        }
    };

    let hello = rpc(1, "hello", json!({}));
    assert_eq!(hello["ok"], true, "{hello}");
    assert_eq!(hello["result"]["name"], "gade-core");

    let opened = rpc(
        2,
        "workspace.open",
        json!({ "path": workspace.to_string_lossy() }),
    );
    assert_eq!(opened["ok"], true, "{opened}");
    assert_eq!(opened["result"]["index"], "background");

    // A second call must not wait on the watcher or the index.
    let again = rpc(3, "hello", json!({}));
    assert_eq!(again["ok"], true, "{again}");

    let secret = format!("gade-pipetest-{}", std::process::id());
    let configured = rpc(
        4,
        "providers.configure",
        json!({
            "id": "qwencloud",
            "family": "openai",
            "endpoint": "https://token-plan.maas.qwencloudapi.com/compatible-mode/v1",
            "model": "qwen-plus",
            "api_key": "sk-test-not-a-real-key",
            "secret_name": secret,
        }),
    );
    assert_eq!(configured["ok"], true, "{configured}");
    let defaulted = rpc(5, "providers.set_default", json!({ "id": "qwencloud" }));
    assert_eq!(defaulted["ok"], true, "{defaulted}");
    let present = rpc(6, "secrets.get", json!({ "name": secret }));
    assert_eq!(present["ok"], true, "{present}");
    assert_eq!(present["result"]["present"], true);
    let deleted = rpc(7, "secrets.delete", json!({ "name": secret }));
    assert_eq!(deleted["ok"], true, "{deleted}");
}
