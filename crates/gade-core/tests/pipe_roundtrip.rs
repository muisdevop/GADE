//! Windows named-pipe round-trip: hello over `gade-core --pipe`.

#![cfg(windows)]

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

#[test]
fn pipe_hello_roundtrip() {
    let exe = env!("CARGO_BIN_EXE_gade-core");
    let name = format!(
        r"\\.\pipe\gade-test-{}-{}",
        std::process::id(),
        ulid::Ulid::new()
    );

    let mut child = Command::new(exe)
        .arg("--pipe")
        .arg(&name)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn gade-core");

    // Wait briefly for the pipe to exist.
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
    let mut stream = stream.expect("connect to named pipe");

    writeln!(stream, r#"{{"id":1,"method":"hello","params":{{}}}}"#).unwrap();
    stream.flush().unwrap();

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    let v: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(v["ok"], true);
    assert_eq!(v["result"]["name"], "gade-core");

    let _ = child.kill();
    let _ = child.wait();
}
