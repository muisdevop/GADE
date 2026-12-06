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
    // A burst of saves must not fill the pipe before the next RPC is read.
    for _ in 0..4 {
        let Ok(batch) = w.rx.try_recv() else {
            break;
        };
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

struct WatchKick {
    rx: mpsc::Receiver<Result<WatchHandle, String>>,
}

/// Start or replace the watcher without blocking the RPC loop.
///
/// `notify`'s recursive watch of a large tree (and the first flood of events)
/// used to run on this thread, after `workspace.open` had written its reply but
/// before the loop could read the next call. Indexing is a different thread;
/// the watcher has to be one too (FR-INDEX-006).
fn poll_watch(
    state: &State,
    watch: &mut Option<WatchHandle>,
    watched: &mut Option<std::path::PathBuf>,
    kick: &mut Option<WatchKick>,
    failed: &mut bool,
) {
    let desired = state
        .workspace
        .as_ref()
        .map(|opened| opened.ws.root().to_path_buf());
    if watched.as_ref() != desired.as_ref() {
        *watch = None;
        *kick = None;
        *watched = None;
        *failed = false;
    }
    if let Some(pending) = kick.as_ref() {
        match pending.rx.try_recv() {
            Ok(Ok(handle)) => {
                *watch = Some(handle);
                *kick = None;
            }
            Ok(Err(err)) => {
                eprintln!("gade-core: watcher failed: {err}");
                *kick = None;
                *failed = true;
            }
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => {
                *kick = None;
                *failed = true;
            }
        }
    }
    if watch.is_some() || kick.is_some() || *failed {
        return;
    }
    let Some(root) = desired else {
        return;
    };
    let excludes = state
        .workspace
        .as_ref()
        .and_then(|opened| opened.db.excludes().ok())
        .unwrap_or_default();
    let (tx, rx) = mpsc::channel();
    let spawn_root = root.clone();
    thread::spawn(move || {
        let result = watch::start_watching(spawn_root, excludes).map_err(|err| err.to_string());
        let _ = tx.send(result);
    });
    *watched = Some(root);
    *kick = Some(WatchKick { rx });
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
    let mut watched: Option<std::path::PathBuf> = None;
    let mut watch_kick: Option<WatchKick> = None;
    let mut watch_failed = false;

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
        poll_watch(
            &state,
            &mut watch,
            &mut watched,
            &mut watch_kick,
            &mut watch_failed,
        );
        {
            let mut out = writer
                .lock()
                .map_err(|_| io::Error::other("writer lock poisoned"))?;
            drain_watch(&mut state, &watch, &mut *out)?;
        }

        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(line) => {
                {
                    let mut out = writer
                        .lock()
                        .map_err(|_| io::Error::other("writer lock poisoned"))?;
                    // Reply is on the pipe before we even ask the watcher to start.
                    handle_line(&mut state, &line, &mut *out)?;
                }
                poll_watch(
                    &state,
                    &mut watch,
                    &mut watched,
                    &mut watch_kick,
                    &mut watch_failed,
                );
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
