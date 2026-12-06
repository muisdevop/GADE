//! Debounced workspace file watcher. Emits path+hash; body stays off the wire.

use crate::ignore_walk::{path_ignored, rel_from_root};
use gade_platform::content_hash;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

pub struct WatchHandle {
    _watcher: RecommendedWatcher,
    pub rx: Receiver<Vec<(String, String)>>,
}

pub fn start_watching(root: PathBuf, excludes: Vec<String>) -> Result<WatchHandle, String> {
    let (raw_tx, raw_rx) = mpsc::channel::<PathBuf>();
    let (out_tx, out_rx) = mpsc::channel::<Vec<(String, String)>>();

    let mut watcher =
        notify::recommended_watcher(move |res: Result<notify::Event, notify::Error>| {
            if let Ok(event) = res {
                if matches!(
                    event.kind,
                    EventKind::Modify(_) | EventKind::Create(_) | EventKind::Remove(_)
                ) {
                    for path in event.paths {
                        let _ = raw_tx.send(path);
                    }
                }
            }
        })
        .map_err(|e| e.to_string())?;

    watcher
        .watch(&root, RecursiveMode::Recursive)
        .map_err(|e| e.to_string())?;

    let ignore = workspace_ignore(&root);
    thread::spawn(move || debounce_loop(root, excludes, ignore, raw_rx, out_tx));

    Ok(WatchHandle {
        _watcher: watcher,
        rx: out_rx,
    })
}

fn workspace_ignore(root: &Path) -> Gitignore {
    let mut builder = GitignoreBuilder::new(root);
    for name in [".gitignore", ".gadeignore"] {
        let path = root.join(name);
        if path.is_file() {
            if let Some(err) = builder.add(&path) {
                eprintln!("gade-core: {name}: {err}");
            }
        }
    }
    builder.build().unwrap_or_else(|err| {
        eprintln!("gade-core: ignore rules: {err}");
        Gitignore::empty()
    })
}

fn gitignored(ignore: &Gitignore, root: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(root) else {
        return true;
    };
    if rel.as_os_str().is_empty() {
        return false;
    }
    ignore
        .matched_path_or_any_parents(rel, path.is_dir())
        .is_ignore()
}

fn debounce_loop(
    root: PathBuf,
    excludes: Vec<String>,
    ignore: Gitignore,
    raw_rx: Receiver<PathBuf>,
    out_tx: Sender<Vec<(String, String)>>,
) {
    let mut pending: HashMap<PathBuf, Instant> = HashMap::new();
    loop {
        // Wait for at least one event, then drain with a short debounce window.
        match raw_rx.recv_timeout(Duration::from_millis(200)) {
            Ok(path) => {
                pending.insert(path, Instant::now());
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
        while let Ok(path) = raw_rx.try_recv() {
            pending.insert(path, Instant::now());
        }
        if pending.is_empty() {
            continue;
        }
        let ready: Vec<PathBuf> = pending
            .iter()
            .filter(|(_, t)| t.elapsed() >= Duration::from_millis(150))
            .map(|(p, _)| p.clone())
            .collect();
        if ready.is_empty() {
            continue;
        }
        let mut batch = Vec::new();
        for path in ready {
            pending.remove(&path);
            if gitignored(&ignore, &root, &path) {
                continue;
            }
            if let Some(rel) = rel_from_root(&root, &path) {
                if path_ignored(&root, &rel, &excludes) {
                    continue;
                }
                let hash = if path.is_file() {
                    match std::fs::read(&path) {
                        Ok(bytes) => content_hash(&bytes),
                        Err(_) => continue,
                    }
                } else {
                    content_hash(b"")
                };
                batch.push((rel, hash));
            }
        }
        if !batch.is_empty() && out_tx.send(batch).is_err() {
            return;
        }
    }
}

pub fn hash_file(path: &Path) -> Option<String> {
    std::fs::read(path).ok().map(|b| content_hash(&b))
}
