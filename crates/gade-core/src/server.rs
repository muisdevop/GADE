//! Transports: stdio (headless / smoke) and named pipe (window).

use crate::protocol::{EventEnvelope, Request, Response, EVENT_SCHEMA};
use crate::watch::{self, WatchHandle};
use crate::State;
use gade_platform::PipeListener;
use serde_json::json;
use std::io::{self, BufRead, BufReader, Write};
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Process one request line: subscribe replay, response, then newly emitted events.
pub fn handle_line<W: Write>(state: &mut State, trimmed: &str, out: &mut W) -> io::Result<()> {
    let response = match serde_json::from_str::<Request>(trimmed) {
        Ok(request) => state.dispatch(request),
        Err(e) => Response::err(0, "BAD_REQUEST", format!("invalid request: {e}")),
    };

    if let Some(replay) = state.take_subscribe_replay() {
        for ev in replay {
            write_event(out, &ev)?;
        }
    }

    serde_json::to_writer(&mut *out, &response)?;
    out.write_all(b"\n")?;

    for ev in state.take_emitted() {
        write_event(out, &ev)?;
    }
    out.flush()?;
    Ok(())
}

fn write_event<W: Write>(out: &mut W, ev: &EventEnvelope) -> io::Result<()> {
    serde_json::to_writer(&mut *out, ev)?;
    out.write_all(b"\n")?;
    Ok(())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn run_stdio() -> io::Result<()> {
    let stdin = io::stdin();
    let mut reader = stdin.lock();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());
    let mut state = State::new();
    let mut line = String::new();

    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 {
            return Ok(());
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        handle_line(&mut state, trimmed, &mut out)?;
    }
}

fn drain_watch<W: Write>(
    state: &mut State,
    watch: &Option<WatchHandle>,
    out: &mut W,
) -> io::Result<()> {
    let Some(w) = watch else {
        return Ok(());
    };
    while let Ok(batch) = w.rx.try_recv() {
        for (rel, hash) in batch {
            if let Err((code, msg)) = state.note_external_change(&rel, &hash) {
                eprintln!("gade-core: watch emit failed: {code}: {msg}");
            }
        }
        for ev in state.take_emitted() {
            write_event(out, &ev)?;
        }
        out.flush()?;
    }
    Ok(())
}

fn maybe_start_watch(state: &State, watch: &mut Option<WatchHandle>) {
    if watch.is_some() {
        return;
    }
    let Some(opened) = state.workspace.as_ref() else {
        return;
    };
    let root = opened.ws.root().to_path_buf();
    let excludes = opened.db.excludes().unwrap_or_default();
    match watch::start_watching(root, excludes) {
        Ok(h) => *watch = Some(h),
        Err(e) => eprintln!("gade-core: watcher failed: {e}"),
    }
}

fn is_interrupt_method(method: &str) -> bool {
    method == "agent.cancel" || method == "agent.pause"
}

/// Named pipe session: one client, JSON lines both ways (FR-SEC-040).
///
/// Cancel/pause are handled on the reader thread so they take effect within 1 s
/// even while the main loop is blocked inside a long `exec`.
pub fn run_pipe_session(pipe_name: &str) -> io::Result<()> {
    let listener = PipeListener::bind(pipe_name)?;
    eprintln!("gade-core: listening on {}", listener.name());
    let stream = listener.accept()?;
    let writer_stream = stream.try_clone()?;
    let mut reader = BufReader::new(stream);
    let writer = Arc::new(Mutex::new(writer_stream));
    let mut state = State::new();
    let cancel = state.cancel_flag();
    let mut watch: Option<WatchHandle> = None;

    let (tx, rx) = mpsc::sync_channel::<String>(64);
    let writer_r = Arc::clone(&writer);
    let cancel_r = Arc::clone(&cancel);

    thread::spawn(move || {
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {}
                Err(_) => break,
            }
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(req) = serde_json::from_str::<Request>(trimmed) {
                if is_interrupt_method(&req.method) {
                    let t0 = Instant::now();
                    cancel_r.store(true, Ordering::SeqCst);
                    let within_ms = t0.elapsed().as_millis();
                    let paused = req.method == "agent.pause";
                    let result = if paused {
                        json!({ "paused": true, "within_ms": within_ms })
                    } else {
                        json!({ "cancelled": true, "within_ms": within_ms })
                    };
                    let response = Response::ok(req.id, result);
                    let ev = EventEnvelope {
                        schema: EVENT_SCHEMA,
                        id: ulid::Ulid::new().to_string(),
                        seq: 0,
                        ts: now_ms() as i64,
                        session: String::new(),
                        project: String::new(),
                        causation: None,
                        idem: None,
                        event_type: if paused {
                            "agent.paused".into()
                        } else {
                            "agent.cancelled".into()
                        },
                        payload: json!({ "reason": "user", "interrupt": true }),
                    };
                    if let Ok(mut out) = writer_r.lock() {
                        let _ = serde_json::to_writer(&mut *out, &response);
                        let _ = out.write_all(b"\n");
                        let _ = write_event(&mut *out, &ev);
                        let _ = out.flush();
                    }
                    continue;
                }
            }
            if tx.send(trimmed.to_string()).is_err() {
                break;
            }
        }
    });

    loop {
        {
            let mut out = writer
                .lock()
                .map_err(|_| io::Error::other("writer lock poisoned"))?;
            drain_watch(&mut state, &watch, &mut *out)?;
        }

        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(line) => {
                let mut out = writer
                    .lock()
                    .map_err(|_| io::Error::other("writer lock poisoned"))?;
                handle_line(&mut state, &line, &mut *out)?;
                maybe_start_watch(&state, &mut watch);
                drain_watch(&mut state, &watch, &mut *out)?;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    Ok(())
}

pub fn run() -> io::Result<()> {
    run_stdio()
}
