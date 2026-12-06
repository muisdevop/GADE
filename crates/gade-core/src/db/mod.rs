//! SQLite stores outside the user's repo (FR-DATA-001).

mod global;
mod workspace;

pub use global::GlobalDb;
pub use workspace::{JournalEntry, JournalRow, WorkspaceDb};

use rusqlite::{Connection, OptionalExtension};
use std::path::Path;

pub const SCHEMA_MAJOR: u32 = 1;
pub const SCHEMA_MINOR: u32 = 6;

pub type Fault = (String, String);

pub fn open_connection(path: &Path) -> Result<Connection, Fault> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            (
                "IO".to_string(),
                format!("cannot create database directory: {e}"),
            )
        })?;
    }
    let conn = Connection::open(path)
        .map_err(|e| ("IO".to_string(), format!("open database: {e}")))?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
         PRAGMA foreign_keys=ON;
         PRAGMA busy_timeout=5000;",
    )
    .map_err(|e| ("IO".to_string(), format!("pragma: {e}")))?;
    Ok(conn)
}

pub fn read_schema_major(conn: &Connection) -> Result<Option<u32>, Fault> {
    let exists: bool = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='meta'",
            [],
            |_| Ok(true),
        )
        .optional()
        .map_err(|e| ("IO".to_string(), e.to_string()))?
        .unwrap_or(false);
    if !exists {
        return Ok(None);
    }
    let major: String = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'schema_major'",
            [],
            |r| r.get(0),
        )
        .map_err(|e| ("IO".to_string(), e.to_string()))?;
    major
        .parse::<u32>()
        .map(Some)
        .map_err(|_| ("IO".to_string(), "invalid schema_major".into()))
}

pub fn refuse_if_newer(conn: &Connection) -> Result<(), Fault> {
    if let Some(major) = read_schema_major(conn)? {
        if major > SCHEMA_MAJOR {
            return Err((
                "SCHEMA_NEWER".to_string(),
                format!(
                    "database schema major {major} requires a newer GADE; this binary supports {SCHEMA_MAJOR}"
                ),
            ));
        }
    }
    Ok(())
}

pub fn set_schema_version(conn: &Connection) -> Result<(), Fault> {
    conn.execute(
        "INSERT INTO meta(key, value) VALUES ('schema_major', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [SCHEMA_MAJOR.to_string()],
    )
    .map_err(|e| ("IO".to_string(), e.to_string()))?;
    conn.execute(
        "INSERT INTO meta(key, value) VALUES ('schema_minor', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        [SCHEMA_MINOR.to_string()],
    )
    .map_err(|e| ("IO".to_string(), e.to_string()))?;
    Ok(())
}
