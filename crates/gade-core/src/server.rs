//! The stdio transport. One JSON request per line in, one response per line out.
//! Logging goes to stderr so that stdout carries the protocol and nothing else.

use crate::protocol::{Request, Response};
use crate::State;
use std::io::{self, BufRead, Write};

pub fn run() -> io::Result<()> {
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());
    let mut state = State::new();
    let mut line = String::new();

    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Ok(()); // window closed the pipe
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let response = match serde_json::from_str::<Request>(trimmed) {
            Ok(request) => state.dispatch(request),
            Err(e) => Response::err(0, "BAD_REQUEST", format!("invalid request: {e}")),
        };

        serde_json::to_writer(&mut out, &response)?;
        out.write_all(b"\n")?;
        out.flush()?;
    }
}
