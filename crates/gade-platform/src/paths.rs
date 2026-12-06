//! Locations outside the user's repository where GADE keeps its own state.

use std::env;
use std::path::PathBuf;

/// Root of GADE's own data: `%LOCALAPPDATA%\gade` on Windows, overridable with
/// `GADE_DATA_DIR` for tests.
pub fn data_dir() -> PathBuf {
    if let Ok(override_dir) = env::var("GADE_DATA_DIR") {
        if !override_dir.trim().is_empty() {
            return PathBuf::from(override_dir);
        }
    }
    let base = env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share")))
        .unwrap_or_else(env::temp_dir);
    base.join("gade")
}

pub fn global_db_path() -> PathBuf {
    data_dir().join("global.db")
}

pub fn workspace_db_dir(root_hash: &str) -> PathBuf {
    data_dir().join("workspaces").join(root_hash)
}

pub fn workspace_db_path(root_hash: &str) -> PathBuf {
    workspace_db_dir(root_hash).join("workspace.db")
}

/// Stable directory key for a canonical workspace root.
pub fn workspace_root_hash(canonical_root: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(canonical_root.as_bytes());
    format!("{:x}", h.finalize())
}
