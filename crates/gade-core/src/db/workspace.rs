use super::{open_connection, refuse_if_newer, set_schema_version, Fault, SCHEMA_MAJOR};
use gade_platform::{workspace_db_path, workspace_root_hash};
use rusqlite::{Connection, OptionalExtension};
use serde_json::Value;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct JournalRow {
    pub id: String,
    pub path: String,
    pub before_hash: String,
    pub after_hash: String,
    pub idem: Option<String>,
    pub status: String,
    pub result_json: Option<String>,
}

#[derive(Debug, Clone)]
pub struct JournalEntry {
    pub path: String,
    pub before_hash: String,
    pub before_bytes: Vec<u8>,
    pub after_hash: String,
}

pub struct WorkspaceDb {
    conn: Connection,
    pub root_hash: String,
    path: PathBuf,
}

impl WorkspaceDb {
    pub fn open_for_root(canonical_root: &str) -> Result<Self, Fault> {
        let root_hash = workspace_root_hash(canonical_root);
        let path = workspace_db_path(&root_hash);
        let conn = open_connection(&path)?;
        refuse_if_newer(&conn)?;
        migrate(&conn)?;
        Ok(Self {
            conn,
            root_hash,
            path,
        })
    }

    #[cfg(test)]
    pub fn open_at(path: PathBuf, root_hash: &str) -> Result<Self, Fault> {
        let conn = open_connection(&path)?;
        refuse_if_newer(&conn)?;
        migrate(&conn)?;
        Ok(Self {
            conn,
            root_hash: root_hash.to_string(),
            path,
        })
    }

    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Ensure one durable editor session exists; return its id and next seq.
    pub fn ensure_editor_session(&self) -> Result<(String, u64), Fault> {
        let existing: Option<(String,)> = self
            .conn
            .query_row(
                "SELECT id FROM sessions WHERE kind = 'editor' ORDER BY created_at ASC LIMIT 1",
                [],
                |r| Ok((r.get(0)?,)),
            )
            .optional()
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let session_id = if let Some((id,)) = existing {
            id
        } else {
            let id = ulid::Ulid::new().to_string();
            self.conn
                .execute(
                    "INSERT INTO sessions(id, kind, created_at) VALUES (?1, 'editor', ?2)",
                    rusqlite::params![id, now_ms()],
                )
                .map_err(|e| ("IO".to_string(), e.to_string()))?;
            id
        };
        let next: u64 = self
            .conn
            .query_row(
                "SELECT COALESCE(MAX(seq), 0) FROM events WHERE session = ?1",
                [&session_id],
                |r| r.get::<_, i64>(0),
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))? as u64;
        Ok((session_id, next))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn append_event(
        &self,
        seq: u64,
        id: &str,
        schema: u16,
        session: &str,
        project: &str,
        causation: Option<&str>,
        idem: Option<&str>,
        event_type: &str,
        payload: &Value,
    ) -> Result<(), Fault> {
        let payload_json =
            serde_json::to_string(payload).map_err(|e| ("IO".to_string(), e.to_string()))?;
        self.conn
            .execute(
                "INSERT INTO events(seq, id, schema, ts, session, project, causation, idem, type, payload)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                rusqlite::params![
                    seq as i64,
                    id,
                    schema as i64,
                    now_ms(),
                    session,
                    project,
                    causation,
                    idem,
                    event_type,
                    payload_json,
                ],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    pub fn events_after(&self, session: &str, last_seq: u64) -> Result<Vec<Value>, Fault> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT seq, id, schema, ts, session, project, causation, idem, type, payload
                 FROM events WHERE session = ?1 AND seq > ?2 ORDER BY seq ASC",
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let rows = stmt
            .query_map(rusqlite::params![session, last_seq as i64], |r| {
                let payload_str: String = r.get(9)?;
                let payload: Value = serde_json::from_str(&payload_str).unwrap_or(Value::Null);
                Ok(serde_json::json!({
                    "schema": r.get::<_, i64>(2)? as u16,
                    "id": r.get::<_, String>(1)?,
                    "seq": r.get::<_, i64>(0)? as u64,
                    "ts": r.get::<_, i64>(3)?,
                    "session": r.get::<_, String>(4)?,
                    "project": r.get::<_, String>(5)?,
                    "causation": r.get::<_, Option<String>>(6)?,
                    "idem": r.get::<_, Option<String>>(7)?,
                    "type": r.get::<_, String>(8)?,
                    "payload": payload,
                }))
            })
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| ("IO".to_string(), e.to_string()))?);
        }
        Ok(out)
    }

    pub fn find_journal_by_idem(&self, idem: &str) -> Result<Option<JournalRow>, Fault> {
        self.conn
            .query_row(
                "SELECT id, path, before_hash, after_hash, idem, status, result_json
                 FROM journal WHERE idem = ?1",
                [idem],
                |r| {
                    Ok(JournalRow {
                        id: r.get(0)?,
                        path: r.get(1)?,
                        before_hash: r.get(2)?,
                        after_hash: r.get(3)?,
                        idem: r.get(4)?,
                        status: r.get(5)?,
                        result_json: r.get(6)?,
                    })
                },
            )
            .optional()
            .map_err(|e| ("IO".to_string(), e.to_string()))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn insert_journal_pending(
        &self,
        id: &str,
        path: &str,
        before_bytes: &[u8],
        before_hash: &str,
        after_hash: &str,
        idem: Option<&str>,
        session: Option<&str>,
        actor: &str,
    ) -> Result<(), Fault> {
        self.conn
            .execute(
                "INSERT INTO journal(id, path, actor, before_bytes, before_hash, after_hash, idem, status, created_at, result_json, session)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending', ?8, NULL, ?9)",
                rusqlite::params![
                    id,
                    path,
                    actor,
                    before_bytes,
                    before_hash,
                    after_hash,
                    idem,
                    now_ms(),
                    session,
                ],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    /// (path, before_hash, before_bytes, after_hash)
    pub fn journal_for_session(&self, session: &str) -> Result<Vec<JournalEntry>, Fault> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT path, before_hash, before_bytes, after_hash FROM journal
                 WHERE session = ?1 AND status = 'applied'
                 ORDER BY created_at ASC",
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let rows = stmt
            .query_map([session], |r| {
                Ok(JournalEntry {
                    path: r.get(0)?,
                    before_hash: r.get(1)?,
                    before_bytes: r.get(2)?,
                    after_hash: r.get(3)?,
                })
            })
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| ("IO".to_string(), e.to_string()))?);
        }
        Ok(out)
    }

    pub fn write_lease(&self) -> Result<Option<String>, Fault> {
        self.conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'write_lease'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| ("IO".to_string(), e.to_string()))
    }

    pub fn set_write_lease(&self, session: &str) -> Result<(), Fault> {
        self.conn
            .execute(
                "INSERT INTO meta(key, value) VALUES ('write_lease', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [session],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    /// A second session on this checkout. It does not take the write lease.
    pub fn create_session(&self, kind: &str) -> Result<String, Fault> {
        if kind.is_empty()
            || !kind
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(("BAD_PARAMS".into(), "invalid session kind".into()));
        }
        let id = ulid::Ulid::new().to_string();
        self.conn
            .execute(
                "INSERT INTO sessions(id, kind, created_at) VALUES (?1, ?2, ?3)",
                rusqlite::params![id, kind, now_ms()],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(id)
    }

    pub fn set_session_worktree(&self, id: &str, path: &str) -> Result<(), Fault> {
        let n = self
            .conn
            .execute(
                "UPDATE sessions SET worktree = ?1 WHERE id = ?2",
                rusqlite::params![path, id],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        if n == 0 {
            return Err(("NO_SESSION".into(), format!("unknown session {id}")));
        }
        Ok(())
    }

    pub fn session_worktree(&self, id: &str) -> Result<Option<String>, Fault> {
        let found = self
            .conn
            .query_row(
                "SELECT worktree FROM sessions WHERE id = ?1",
                [id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        match found {
            Some(path) => Ok(path),
            None => Err(("NO_SESSION".into(), format!("unknown session {id}"))),
        }
    }

    pub fn mark_journal_applied(&self, id: &str, result: &Value) -> Result<(), Fault> {
        let json = serde_json::to_string(result).map_err(|e| ("IO".to_string(), e.to_string()))?;
        self.conn
            .execute(
                "UPDATE journal SET status = 'applied', result_json = ?1 WHERE id = ?2",
                rusqlite::params![json, id],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    pub fn pending_journal(&self) -> Result<Vec<JournalRow>, Fault> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, path, before_hash, after_hash, idem, status, result_json
                 FROM journal WHERE status = 'pending'",
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(JournalRow {
                    id: r.get(0)?,
                    path: r.get(1)?,
                    before_hash: r.get(2)?,
                    after_hash: r.get(3)?,
                    idem: r.get(4)?,
                    status: r.get(5)?,
                    result_json: r.get(6)?,
                })
            })
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| ("IO".to_string(), e.to_string()))?);
        }
        Ok(out)
    }

    pub fn excludes(&self) -> Result<Vec<String>, Fault> {
        let mut stmt = self
            .conn
            .prepare("SELECT pattern FROM excludes ORDER BY pattern")
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let rows = stmt
            .query_map([], |r| r.get(0))
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| ("IO".to_string(), e.to_string()))?);
        }
        Ok(out)
    }

    pub fn save_draft(&self, path: &str, content: &str) -> Result<(), Fault> {
        self.conn
            .execute(
                "INSERT INTO drafts(path, content, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(path) DO UPDATE SET content = excluded.content, updated_at = excluded.updated_at",
                rusqlite::params![path, content, now_ms()],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    pub fn load_draft(&self, path: &str) -> Result<Option<String>, Fault> {
        self.conn
            .query_row("SELECT content FROM drafts WHERE path = ?1", [path], |r| {
                r.get(0)
            })
            .optional()
            .map_err(|e| ("IO".to_string(), e.to_string()))
    }

    pub fn clear_draft(&self, path: &str) -> Result<(), Fault> {
        self.conn
            .execute("DELETE FROM drafts WHERE path = ?1", [path])
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    pub fn all_drafts(&self) -> Result<Vec<(String, String)>, Fault> {
        let mut stmt = self
            .conn
            .prepare("SELECT path, content FROM drafts")
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| ("IO".to_string(), e.to_string()))?);
        }
        Ok(out)
    }

    pub fn mode(&self) -> Result<String, Fault> {
        self.conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'autonomy_mode'",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| ("IO".to_string(), e.to_string()))
            .map(|v| v.unwrap_or_else(|| "chat".into()))
    }

    pub fn set_mode(&self, mode: &str) -> Result<(), Fault> {
        self.conn
            .execute(
                "INSERT INTO meta(key, value) VALUES ('autonomy_mode', ?1)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [mode],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    pub fn add_message(
        &self,
        session: &str,
        role: &str,
        content: &str,
        meta: Option<&Value>,
    ) -> Result<String, Fault> {
        let id = ulid::Ulid::new().to_string();
        let meta_json = meta
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        self.conn
            .execute(
                "INSERT INTO messages(id, session, role, content, created_at, meta)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![id, session, role, content, now_ms(), meta_json],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(id)
    }

    pub fn list_messages(&self, session: &str, limit: usize) -> Result<Vec<Value>, Fault> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, role, content, created_at, meta FROM messages
                 WHERE session = ?1 ORDER BY created_at ASC LIMIT ?2",
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let rows = stmt
            .query_map(rusqlite::params![session, limit as i64], |r| {
                let meta_s: Option<String> = r.get(4)?;
                let meta: Value = meta_s
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or(Value::Null);
                Ok(serde_json::json!({
                    "id": r.get::<_, String>(0)?,
                    "role": r.get::<_, String>(1)?,
                    "content": r.get::<_, String>(2)?,
                    "created_at": r.get::<_, i64>(3)?,
                    "meta": meta,
                }))
            })
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| ("IO".to_string(), e.to_string()))?);
        }
        Ok(out)
    }

    pub fn list_journal_summary(&self, session: &str) -> Result<Vec<Value>, Fault> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, path, actor, before_hash, after_hash, created_at, status
                 FROM journal
                 WHERE session = ?1 AND status = 'applied'
                 ORDER BY created_at ASC",
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let rows = stmt
            .query_map([session], |r| {
                Ok(serde_json::json!({
                    "id": r.get::<_, String>(0)?,
                    "path": r.get::<_, String>(1)?,
                    "actor": r.get::<_, String>(2)?,
                    "before_hash": r.get::<_, String>(3)?,
                    "after_hash": r.get::<_, String>(4)?,
                    "created_at": r.get::<_, i64>(5)?,
                    "status": r.get::<_, String>(6)?,
                }))
            })
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| ("IO".to_string(), e.to_string()))?);
        }
        Ok(out)
    }

    pub fn insert_proposal(
        &self,
        id: &str,
        session: &str,
        path: &str,
        base_hash: &str,
        content: &str,
    ) -> Result<(), Fault> {
        self.conn
            .execute(
                "INSERT INTO proposals(id, session, path, base_hash, content, status, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'pending', ?6)",
                rusqlite::params![id, session, path, base_hash, content, now_ms()],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    pub fn list_proposals(&self, status: Option<&str>) -> Result<Vec<Value>, Fault> {
        let mut sql = String::from(
            "SELECT id, session, path, base_hash, content, status, created_at FROM proposals",
        );
        if status.is_some() {
            sql.push_str(" WHERE status = ?1");
        }
        sql.push_str(" ORDER BY created_at ASC");
        let mut stmt = self
            .conn
            .prepare(&sql)
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let map_row = |r: &rusqlite::Row| -> rusqlite::Result<Value> {
            Ok(serde_json::json!({
                "id": r.get::<_, String>(0)?,
                "session": r.get::<_, String>(1)?,
                "path": r.get::<_, String>(2)?,
                "base_hash": r.get::<_, String>(3)?,
                "content": r.get::<_, String>(4)?,
                "status": r.get::<_, String>(5)?,
                "created_at": r.get::<_, i64>(6)?,
            }))
        };
        let rows = if let Some(st) = status {
            stmt.query_map([st], map_row)
        } else {
            stmt.query_map([], map_row)
        }
        .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| ("IO".to_string(), e.to_string()))?);
        }
        Ok(out)
    }

    pub fn get_proposal(&self, id: &str) -> Result<Option<Value>, Fault> {
        self.conn
            .query_row(
                "SELECT id, session, path, base_hash, content, status, created_at
                 FROM proposals WHERE id = ?1",
                [id],
                |r| {
                    Ok(serde_json::json!({
                        "id": r.get::<_, String>(0)?,
                        "session": r.get::<_, String>(1)?,
                        "path": r.get::<_, String>(2)?,
                        "base_hash": r.get::<_, String>(3)?,
                        "content": r.get::<_, String>(4)?,
                        "status": r.get::<_, String>(5)?,
                        "created_at": r.get::<_, i64>(6)?,
                    }))
                },
            )
            .optional()
            .map_err(|e| ("IO".to_string(), e.to_string()))
    }

    pub fn set_proposal_status(&self, id: &str, status: &str) -> Result<(), Fault> {
        let n = self
            .conn
            .execute(
                "UPDATE proposals SET status = ?1 WHERE id = ?2",
                rusqlite::params![status, id],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        if n == 0 {
            return Err(("NO_PROPOSAL".into(), format!("unknown proposal {id}")));
        }
        Ok(())
    }

    pub fn update_proposal_content(
        &self,
        id: &str,
        base_hash: &str,
        content: &str,
    ) -> Result<(), Fault> {
        let n = self
            .conn
            .execute(
                "UPDATE proposals SET base_hash = ?1, content = ?2 WHERE id = ?3 AND status = 'pending'",
                rusqlite::params![base_hash, content, id],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        if n == 0 {
            return Err(("NO_PROPOSAL".into(), format!("no pending proposal {id}")));
        }
        Ok(())
    }

    pub fn insert_approval(
        &self,
        id: &str,
        session: &str,
        tool: &str,
        risk: &str,
        action_hash: &str,
        payload: &Value,
    ) -> Result<(), Fault> {
        let payload_json =
            serde_json::to_string(payload).map_err(|e| ("IO".to_string(), e.to_string()))?;
        self.conn
            .execute(
                "INSERT INTO approvals(id, session, tool, risk, action_hash, payload, status, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'pending', ?7)",
                rusqlite::params![id, session, tool, risk, action_hash, payload_json, now_ms()],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    pub fn list_approvals(&self, status: Option<&str>) -> Result<Vec<Value>, Fault> {
        fn map_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
            let payload: String = r.get(5)?;
            let payload: Value = serde_json::from_str(&payload).unwrap_or(Value::Null);
            Ok(serde_json::json!({
                "id": r.get::<_, String>(0)?,
                "session": r.get::<_, String>(1)?,
                "tool": r.get::<_, String>(2)?,
                "risk": r.get::<_, String>(3)?,
                "action_hash": r.get::<_, String>(4)?,
                "payload": payload,
                "status": r.get::<_, String>(6)?,
                "created_at": r.get::<_, i64>(7)?,
                "decision": r.get::<_, Option<String>>(8)?,
            }))
        }
        let mut out = Vec::new();
        if let Some(st) = status {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, session, tool, risk, action_hash, payload, status, created_at, decision
                     FROM approvals WHERE status = ?1 ORDER BY created_at ASC",
                )
                .map_err(|e| ("IO".to_string(), e.to_string()))?;
            let rows = stmt
                .query_map([st], map_row)
                .map_err(|e| ("IO".to_string(), e.to_string()))?;
            for row in rows {
                out.push(row.map_err(|e| ("IO".to_string(), e.to_string()))?);
            }
        } else {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, session, tool, risk, action_hash, payload, status, created_at, decision
                     FROM approvals ORDER BY created_at ASC",
                )
                .map_err(|e| ("IO".to_string(), e.to_string()))?;
            let rows = stmt
                .query_map([], map_row)
                .map_err(|e| ("IO".to_string(), e.to_string()))?;
            for row in rows {
                out.push(row.map_err(|e| ("IO".to_string(), e.to_string()))?);
            }
        }
        Ok(out)
    }

    pub fn get_approval(&self, id: &str) -> Result<Option<Value>, Fault> {
        self.conn
            .query_row(
                "SELECT id, session, tool, risk, action_hash, payload, status, created_at, decision
                 FROM approvals WHERE id = ?1",
                [id],
                |r| {
                    let payload: String = r.get(5)?;
                    let payload: Value = serde_json::from_str(&payload).unwrap_or(Value::Null);
                    Ok(serde_json::json!({
                        "id": r.get::<_, String>(0)?,
                        "session": r.get::<_, String>(1)?,
                        "tool": r.get::<_, String>(2)?,
                        "risk": r.get::<_, String>(3)?,
                        "action_hash": r.get::<_, String>(4)?,
                        "payload": payload,
                        "status": r.get::<_, String>(6)?,
                        "created_at": r.get::<_, i64>(7)?,
                        "decision": r.get::<_, Option<String>>(8)?,
                    }))
                },
            )
            .optional()
            .map_err(|e| ("IO".to_string(), e.to_string()))
    }

    pub fn meta_get(&self, key: &str) -> Result<Option<String>, Fault> {
        self.conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
            .optional()
            .map_err(|e| ("IO".to_string(), e.to_string()))
    }

    pub fn meta_set(&self, key: &str, value: &str) -> Result<(), Fault> {
        self.conn
            .execute(
                "INSERT INTO meta(key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                rusqlite::params![key, value],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    pub fn save_snapshot(
        &self,
        session: &str,
        mode: &str,
        last_seq: u64,
        chat_cursor: Option<&str>,
        turn_json: &str,
    ) -> Result<(), Fault> {
        self.conn
            .execute(
                "INSERT INTO snapshots(session, mode, last_seq, chat_cursor, turn_json, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(session) DO UPDATE SET
                   mode = excluded.mode,
                   last_seq = excluded.last_seq,
                   chat_cursor = excluded.chat_cursor,
                   turn_json = excluded.turn_json,
                   updated_at = excluded.updated_at",
                rusqlite::params![
                    session,
                    mode,
                    last_seq as i64,
                    chat_cursor,
                    turn_json,
                    now_ms()
                ],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    pub fn load_snapshot(&self, session: &str) -> Result<Option<Value>, Fault> {
        self.conn
            .query_row(
                "SELECT mode, last_seq, chat_cursor, turn_json, updated_at FROM snapshots WHERE session = ?1",
                [session],
                |r| {
                    let turn: String = r.get(3)?;
                    let turn: Value = serde_json::from_str(&turn).unwrap_or(Value::Null);
                    Ok(serde_json::json!({
                        "mode": r.get::<_, String>(0)?,
                        "last_seq": r.get::<_, i64>(1)?,
                        "chat_cursor": r.get::<_, Option<String>>(2)?,
                        "turn": turn,
                        "updated_at": r.get::<_, i64>(4)?,
                    }))
                },
            )
            .optional()
            .map_err(|e| ("IO".to_string(), e.to_string()))
    }

    pub fn count_events(&self, session: &str) -> Result<i64, Fault> {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM events WHERE session = ?1",
                [session],
                |r| r.get(0),
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))
    }

    pub fn update_message_content(
        &self,
        id: &str,
        content: &str,
        meta: Option<&Value>,
    ) -> Result<(), Fault> {
        let meta_json = meta
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        self.conn
            .execute(
                "UPDATE messages SET content = ?1, meta = ?2 WHERE id = ?3",
                rusqlite::params![content, meta_json, id],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    pub fn delete_messages(&self, ids: &[String]) -> Result<(), Fault> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        for id in ids {
            tx.execute("DELETE FROM messages WHERE id = ?1", [id])
                .map_err(|e| ("IO".to_string(), e.to_string()))?;
        }
        tx.commit().map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    pub fn add_message_at(
        &self,
        session: &str,
        role: &str,
        content: &str,
        meta: Option<&Value>,
        created_at: i64,
    ) -> Result<String, Fault> {
        let id = ulid::Ulid::new().to_string();
        let meta_json = meta
            .map(serde_json::to_string)
            .transpose()
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        self.conn
            .execute(
                "INSERT INTO messages(id, session, role, content, created_at, meta)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![id, session, role, content, created_at, meta_json],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(id)
    }

    pub fn replace_diagnostics(&self, rows: &[Value], source: &str) -> Result<(), Fault> {
        let tx = self
            .conn
            .unchecked_transaction()
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        tx.execute("DELETE FROM diagnostics", [])
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        for row in rows.iter().take(500) {
            tx.execute(
                "INSERT INTO diagnostics(path, line, col, kind, message, source)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![
                    row.get("path").and_then(|v| v.as_str()).unwrap_or(""),
                    row.get("line").and_then(|v| v.as_i64()).unwrap_or(1),
                    row.get("col").and_then(|v| v.as_i64()).unwrap_or(1),
                    row.get("kind").and_then(|v| v.as_str()).unwrap_or("error"),
                    row.get("message").and_then(|v| v.as_str()).unwrap_or(""),
                    source,
                ],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        }
        tx.commit().map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    pub fn list_diagnostics(&self) -> Result<Vec<Value>, Fault> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT path, line, col, kind, message, source FROM diagnostics ORDER BY path, line, col",
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(serde_json::json!({
                    "path": r.get::<_, String>(0)?,
                    "line": r.get::<_, i64>(1)?,
                    "col": r.get::<_, i64>(2)?,
                    "kind": r.get::<_, String>(3)?,
                    "message": r.get::<_, String>(4)?,
                    "source": r.get::<_, String>(5)?,
                }))
            })
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| ("IO".to_string(), e.to_string()))?);
        }
        Ok(out)
    }

    pub fn resolve_approval(&self, id: &str, decision: &str) -> Result<(), Fault> {
        let n = self
            .conn
            .execute(
                "UPDATE approvals SET status = 'resolved', decision = ?1 WHERE id = ?2 AND status = 'pending'",
                rusqlite::params![decision, id],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        if n == 0 {
            return Err(("NO_APPROVAL".into(), format!("no pending approval {id}")));
        }
        Ok(())
    }
}

fn migrate(conn: &Connection) -> Result<(), Fault> {
    if let Some(m) = super::read_schema_major(conn)? {
        if m > SCHEMA_MAJOR {
            return Err((
                "SCHEMA_NEWER".to_string(),
                format!("schema major {m} is newer than {SCHEMA_MAJOR}"),
            ));
        }
    }
    // Idempotent DDL so minor bumps add tables to existing workspaces.
    conn.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS meta (
           key TEXT PRIMARY KEY NOT NULL,
           value TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS sessions (
           id TEXT PRIMARY KEY NOT NULL,
           kind TEXT NOT NULL,
           created_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS events (
           seq INTEGER NOT NULL,
           id TEXT NOT NULL UNIQUE,
           schema INTEGER NOT NULL,
           ts INTEGER NOT NULL,
           session TEXT NOT NULL,
           project TEXT NOT NULL,
           causation TEXT,
           idem TEXT,
           type TEXT NOT NULL,
           payload TEXT NOT NULL,
           PRIMARY KEY (session, seq),
           FOREIGN KEY (session) REFERENCES sessions(id)
         );
         CREATE TABLE IF NOT EXISTS journal (
           id TEXT PRIMARY KEY NOT NULL,
           path TEXT NOT NULL,
           actor TEXT NOT NULL,
           before_bytes BLOB NOT NULL,
           before_hash TEXT NOT NULL,
           after_hash TEXT NOT NULL,
           idem TEXT UNIQUE,
           status TEXT NOT NULL,
           created_at INTEGER NOT NULL,
           result_json TEXT
         );
         CREATE TABLE IF NOT EXISTS drafts (
           path TEXT PRIMARY KEY NOT NULL,
           content TEXT NOT NULL,
           updated_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS excludes (
           pattern TEXT PRIMARY KEY NOT NULL
         );
         INSERT OR IGNORE INTO excludes(pattern) VALUES ('.git');
         CREATE TABLE IF NOT EXISTS messages (
           id TEXT PRIMARY KEY NOT NULL,
           session TEXT NOT NULL,
           role TEXT NOT NULL,
           content TEXT NOT NULL,
           created_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS proposals (
           id TEXT PRIMARY KEY NOT NULL,
           session TEXT NOT NULL,
           path TEXT NOT NULL,
           base_hash TEXT NOT NULL,
           content TEXT NOT NULL,
           status TEXT NOT NULL,
           created_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS approvals (
           id TEXT PRIMARY KEY NOT NULL,
           session TEXT NOT NULL,
           tool TEXT NOT NULL,
           risk TEXT NOT NULL,
           action_hash TEXT NOT NULL,
           payload TEXT NOT NULL,
           status TEXT NOT NULL,
           created_at INTEGER NOT NULL,
           decision TEXT
         );
         COMMIT;",
    )
    .map_err(|e| ("IO".to_string(), format!("workspace migrate: {e}")))?;
    // Additive columns (ignore if already present).
    let _ = conn.execute("ALTER TABLE journal ADD COLUMN session TEXT", []);
    let _ = conn.execute("ALTER TABLE messages ADD COLUMN meta TEXT", []);
    let _ = conn.execute("ALTER TABLE sessions ADD COLUMN worktree TEXT", []);
    gade_index::apply_schema(conn).map_err(|e| ("IO".to_string(), e))?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS snapshots (
           session TEXT PRIMARY KEY NOT NULL,
           mode TEXT NOT NULL,
           last_seq INTEGER NOT NULL,
           chat_cursor TEXT,
           turn_json TEXT NOT NULL,
           updated_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS diagnostics (
           id INTEGER PRIMARY KEY,
           path TEXT NOT NULL,
           line INTEGER NOT NULL,
           col INTEGER NOT NULL,
           kind TEXT NOT NULL,
           message TEXT NOT NULL,
           source TEXT NOT NULL
         );",
    )
    .map_err(|e| ("IO".to_string(), format!("workspace migrate extras: {e}")))?;
    set_schema_version(conn)?;
    Ok(())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
