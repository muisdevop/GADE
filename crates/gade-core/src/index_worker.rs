//! Background indexer. Editor RPCs never wait on a parse.

use crate::db::open_connection;
use crate::State;
use gade_index::Indexer;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

pub(crate) enum Cmd {
    Reconcile { force: bool },
    Upsert(String),
    Shutdown,
}

pub(crate) struct Note {
    pub kind: String,
    pub payload: Value,
}

const QUEUE_CAP: usize = 512;

pub struct IndexHandle {
    tx: Sender<Cmd>,
    notes: Receiver<Note>,
    queued: Arc<AtomicUsize>,
    overflow: Arc<AtomicBool>,
}

impl Drop for IndexHandle {
    fn drop(&mut self) {
        self.enqueue(Cmd::Shutdown);
    }
}

impl IndexHandle {
    pub(crate) fn enqueue(&self, cmd: Cmd) {
        if matches!(cmd, Cmd::Upsert(_)) && self.queued.load(Ordering::SeqCst) >= QUEUE_CAP {
            // One reconcile catches the files the queue could not hold.
            if self
                .overflow
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
            {
                self.queued.fetch_add(1, Ordering::SeqCst);
                if self.tx.send(Cmd::Reconcile { force: false }).is_err() {
                    self.queued.fetch_sub(1, Ordering::SeqCst);
                    self.overflow.store(false, Ordering::SeqCst);
                }
            }
            return;
        }
        self.queued.fetch_add(1, Ordering::SeqCst);
        if self.tx.send(cmd).is_err() {
            self.queued.fetch_sub(1, Ordering::SeqCst);
        }
    }

    pub(crate) fn queued(&self) -> usize {
        self.queued.load(Ordering::SeqCst)
    }

    pub(crate) fn drain_notes(&self) -> Vec<Note> {
        let mut out = Vec::new();
        while let Ok(note) = self.notes.try_recv() {
            out.push(note);
        }
        out
    }
}

pub(crate) fn spawn(db_path: PathBuf, root: PathBuf, excludes: Vec<String>) -> IndexHandle {
    let (cmd_tx, cmd_rx) = mpsc::channel::<Cmd>();
    let (note_tx, note_rx) = mpsc::channel::<Note>();
    let queued = Arc::new(AtomicUsize::new(0));
    let queued_worker = Arc::clone(&queued);
    let overflow = Arc::new(AtomicBool::new(false));
    let overflow_worker = Arc::clone(&overflow);
    thread::Builder::new()
        .name("gade-index".into())
        .spawn(move || {
            worker_loop(
                db_path,
                root,
                excludes,
                cmd_rx,
                note_tx,
                queued_worker,
                overflow_worker,
            )
        })
        .expect("spawn index worker");
    IndexHandle {
        tx: cmd_tx,
        notes: note_rx,
        queued,
        overflow,
    }
}

impl State {
    pub(crate) fn start_index_worker(&mut self) {
        let Some(opened) = self.workspace.as_mut() else {
            return;
        };
        let db_path = opened.db.path().clone();
        let root = opened.ws.root().to_path_buf();
        let excludes = opened.db.excludes().unwrap_or_default();
        let handle = spawn(db_path, root, excludes);
        handle.enqueue(Cmd::Reconcile { force: false });
        opened.index = Some(handle);
    }

    pub(crate) fn enqueue_reindex(&self, rel: &str) {
        if rel.is_empty() {
            return;
        }
        if let Some(index) = self.workspace.as_ref().and_then(|w| w.index.as_ref()) {
            index.enqueue(Cmd::Upsert(rel.replace('\\', "/")));
        }
    }

    pub(crate) fn drain_index_notes(&mut self) {
        let notes = self
            .workspace
            .as_ref()
            .and_then(|w| w.index.as_ref().map(|i| i.drain_notes()))
            .unwrap_or_default();
        for note in notes {
            if let Err((code, msg)) = self.emit(&note.kind, None, note.payload) {
                eprintln!("gade-core: index event {code}: {msg}");
            }
        }
    }
}

fn worker_loop(
    db_path: PathBuf,
    root: PathBuf,
    excludes: Vec<String>,
    rx: Receiver<Cmd>,
    note_tx: Sender<Note>,
    queued: Arc<AtomicUsize>,
    overflow: Arc<AtomicBool>,
) {
    let conn = match open_connection(&db_path) {
        Ok(conn) => conn,
        Err((code, msg)) => {
            let _ = note_tx.send(Note {
                kind: "index.ready".into(),
                payload: json!({ "ready": false, "error": format!("{code}: {msg}") }),
            });
            drain_rest(&rx, &queued);
            return;
        }
    };
    let mut indexer = match Indexer::new() {
        Ok(indexer) => indexer,
        Err(err) => {
            let _ = gade_index::mark_error(&conn, &err);
            let _ = note_tx.send(Note {
                kind: "index.ready".into(),
                payload: json!({ "ready": false, "error": err }),
            });
            drain_rest(&rx, &queued);
            return;
        }
    };
    while let Ok(cmd) = rx.recv() {
        let mut job = IndexJob {
            indexer: &mut indexer,
            conn: &conn,
            root: &root,
            excludes: &excludes,
            rx: &rx,
            note_tx: &note_tx,
            queued: &queued,
            overflow: &overflow,
        };
        if !dispatch(&mut job, cmd) {
            break;
        }
    }
}

struct IndexJob<'a> {
    indexer: &'a mut Indexer,
    conn: &'a rusqlite::Connection,
    root: &'a std::path::Path,
    excludes: &'a [String],
    rx: &'a Receiver<Cmd>,
    note_tx: &'a Sender<Note>,
    queued: &'a AtomicUsize,
    overflow: &'a AtomicBool,
}

fn drain_rest(rx: &Receiver<Cmd>, queued: &AtomicUsize) {
    while let Ok(_cmd) = rx.try_recv() {
        queued.fetch_sub(1, Ordering::SeqCst);
    }
}

fn dispatch(job: &mut IndexJob<'_>, cmd: Cmd) -> bool {
    match cmd {
        Cmd::Shutdown => {
            job.queued.fetch_sub(1, Ordering::SeqCst);
            false
        }
        Cmd::Reconcile { force } => {
            job.overflow.store(false, Ordering::SeqCst);
            let note_tx = job.note_tx;
            let result = gade_index::reconcile(
                job.indexer,
                job.conn,
                job.root,
                job.excludes,
                force,
                &mut |done, total, path| {
                    let _ = note_tx.send(Note {
                        kind: "index.progress".into(),
                        payload: json!({
                            "files_done": done,
                            "files_total": total,
                            "path": path,
                        }),
                    });
                },
            );
            match result {
                Ok(summary) => {
                    let _ = note_tx.send(Note {
                        kind: "index.ready".into(),
                        payload: summary,
                    });
                }
                Err(err) => {
                    let _ = gade_index::mark_error(job.conn, &err);
                    eprintln!("gade-core: index reconcile: {err}");
                    let _ = note_tx.send(Note {
                        kind: "index.ready".into(),
                        payload: json!({ "ready": false, "error": err }),
                    });
                }
            }
            job.queued.fetch_sub(1, Ordering::SeqCst);
            true
        }
        Cmd::Upsert(path) => {
            thread::sleep(Duration::from_millis(15));
            let mut paths = vec![path];
            let mut follow = Vec::new();
            loop {
                match job.rx.try_recv() {
                    Ok(Cmd::Upsert(next)) => paths.push(next),
                    Ok(other) => follow.push(other),
                    Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
                }
            }
            let count = paths.len();
            let mut seen = HashSet::new();
            let mut unique = Vec::new();
            for rel in paths.into_iter().rev() {
                if seen.insert(rel.clone()) {
                    unique.push(rel);
                }
            }
            unique.reverse();
            // Each file autocommits. A multi-file transaction hides rows from the
            // reader until commit and, on Windows WAL, can fail the read with
            // os error 33. Coalescing above is the batch: duplicate paths collapse
            // and the queue cap stops the channel from growing without bound.
            for rel in &unique {
                if let Err(err) = gade_index::upsert_file(job.indexer, job.conn, job.root, rel) {
                    eprintln!("gade-core: index {rel}: {err}");
                }
            }
            let _ = gade_index::mark_ready(job.conn);
            let _ = job.note_tx.send(Note {
                kind: "index.progress".into(),
                payload: json!({ "incremental": true, "paths": unique }),
            });
            job.queued.fetch_sub(count, Ordering::SeqCst);
            for next in follow {
                if !dispatch(job, next) {
                    return false;
                }
            }
            true
        }
    }
}
