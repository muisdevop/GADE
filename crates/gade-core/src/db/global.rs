use super::{open_connection, refuse_if_newer, set_schema_version, Fault, SCHEMA_MAJOR};
use gade_platform::global_db_path;
use rusqlite::Connection;
use serde_json::Value;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct GlobalDb {
    conn: Connection,
    path: PathBuf,
}

impl GlobalDb {
    pub fn open() -> Result<Self, Fault> {
        Self::open_at(global_db_path())
    }

    pub fn open_at(path: PathBuf) -> Result<Self, Fault> {
        let conn = open_connection(&path)?;
        refuse_if_newer(&conn)?;
        migrate(&conn)?;
        Ok(Self { conn, path })
    }

    pub fn path(&self) -> &PathBuf {
        &self.path
    }

    pub fn touch_recent(&self, workspace_path: &str) -> Result<(), Fault> {
        let now = now_ms();
        self.conn
            .execute(
                "INSERT INTO recent_workspaces(path, opened_at) VALUES (?1, ?2)
                 ON CONFLICT(path) DO UPDATE SET opened_at = excluded.opened_at",
                rusqlite::params![workspace_path, now],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    pub fn recent_workspaces(&self, limit: usize) -> Result<Vec<String>, Fault> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT path FROM recent_workspaces ORDER BY opened_at DESC LIMIT ?1",
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let rows = stmt
            .query_map([limit as i64], |r| r.get(0))
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row.map_err(|e| ("IO".to_string(), e.to_string()))?);
        }
        Ok(out)
    }

    pub fn keymap(&self) -> Result<String, Fault> {
        self.conn
            .query_row("SELECT mode FROM keymap WHERE id = 1", [], |r| r.get(0))
            .map_err(|e| ("IO".to_string(), e.to_string()))
    }

    pub fn set_keymap(&self, mode: &str) -> Result<(), Fault> {
        self.conn
            .execute("UPDATE keymap SET mode = ?1 WHERE id = 1", [mode])
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    pub fn save_editor_state(&self, workspace_path: &str, state: &Value) -> Result<(), Fault> {
        let json = serde_json::to_string(state)
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        self.conn
            .execute(
                "INSERT INTO editor_state(workspace_path, state_json) VALUES (?1, ?2)
                 ON CONFLICT(workspace_path) DO UPDATE SET state_json = excluded.state_json",
                rusqlite::params![workspace_path, json],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    pub fn load_editor_state(&self, workspace_path: &str) -> Result<Option<Value>, Fault> {
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT state_json FROM editor_state WHERE workspace_path = ?1",
                [workspace_path],
                |r| r.get(0),
            )
            .optional_row()?;
        match json {
            Some(s) => Ok(Some(
                serde_json::from_str(&s).map_err(|e| ("IO".to_string(), e.to_string()))?,
            )),
            None => Ok(None),
        }
    }

    pub fn secret_index_add(&self, name: &str) -> Result<(), Fault> {
        self.conn
            .execute(
                "INSERT OR IGNORE INTO secret_index(name, created_at) VALUES (?1, ?2)",
                rusqlite::params![name, now_ms()],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    pub fn secret_index_remove(&self, name: &str) -> Result<(), Fault> {
        self.conn
            .execute("DELETE FROM secret_index WHERE name = ?1", [name])
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    pub fn secret_names(&self) -> Result<Vec<String>, Fault> {
        let mut stmt = self
            .conn
            .prepare("SELECT name FROM secret_index ORDER BY name ASC")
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

    pub fn set_provider_config(&self, id: &str, config: &Value) -> Result<(), Fault> {
        let json =
            serde_json::to_string(config).map_err(|e| ("IO".to_string(), e.to_string()))?;
        self.conn
            .execute(
                "INSERT INTO providers(id, config_json) VALUES (?1, ?2)
                 ON CONFLICT(id) DO UPDATE SET config_json = excluded.config_json",
                rusqlite::params![id, json],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    pub fn get_provider_config(&self, id: &str) -> Result<Option<Value>, Fault> {
        let json: Option<String> = self
            .conn
            .query_row(
                "SELECT config_json FROM providers WHERE id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional_row()?;
        match json {
            Some(s) => Ok(Some(
                serde_json::from_str(&s).map_err(|e| ("IO".to_string(), e.to_string()))?,
            )),
            None => Ok(None),
        }
    }

    pub fn list_provider_configs(&self) -> Result<Vec<Value>, Fault> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, config_json FROM providers ORDER BY id ASC")
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            let (id, json) = row.map_err(|e| ("IO".to_string(), e.to_string()))?;
            let mut cfg: Value =
                serde_json::from_str(&json).map_err(|e| ("IO".to_string(), e.to_string()))?;
            if let Some(obj) = cfg.as_object_mut() {
                obj.insert("id".into(), Value::String(id));
                obj.remove("api_key");
            }
            out.push(cfg);
        }
        Ok(out)
    }

    pub fn append_audit(
        &self,
        kind: &str,
        session: Option<&str>,
        summary: &str,
        detail: &Value,
    ) -> Result<String, Fault> {
        let id = ulid::Ulid::new().to_string();
        let detail_json =
            serde_json::to_string(detail).map_err(|e| ("IO".to_string(), e.to_string()))?;
        self.conn
            .execute(
                "INSERT INTO audit(id, ts, kind, session, summary, detail_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![id, now_ms(), kind, session, summary, detail_json],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(id)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<(), Fault> {
        self.conn
            .execute(
                "INSERT INTO meta(key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                rusqlite::params![key, value],
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        Ok(())
    }

    pub fn get_meta(&self, key: &str) -> Result<Option<String>, Fault> {
        self.conn
            .query_row(
                "SELECT value FROM meta WHERE key = ?1",
                [key],
                |r| r.get(0),
            )
            .optional_row()
    }

    pub fn set_default_provider(&self, id: &str) -> Result<(), Fault> {
        self.set_meta("default_provider", id)
    }

    pub fn default_provider(&self) -> Result<Option<String>, Fault> {
        self.get_meta("default_provider")
    }

    pub fn list_audit(&self, limit: usize) -> Result<Vec<Value>, Fault> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, ts, kind, session, summary, detail_json
                 FROM audit ORDER BY ts DESC LIMIT ?1",
            )
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let rows = stmt
            .query_map([limit as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })
            .map_err(|e| ("IO".to_string(), e.to_string()))?;
        let mut out = Vec::new();
        for row in rows {
            let (id, ts, kind, session, summary, detail_json) =
                row.map_err(|e| ("IO".to_string(), e.to_string()))?;
            let detail: Value =
                serde_json::from_str(&detail_json).unwrap_or(Value::Null);
            out.push(serde_json::json!({
                "id": id,
                "ts": ts,
                "kind": kind,
                "session": session,
                "summary": summary,
                "detail": detail,
            }));
        }
        Ok(out)
    }
}

trait OptionalRow<T> {
    fn optional_row(self) -> Result<Option<T>, Fault>;
}

impl<T> OptionalRow<T> for Result<T, rusqlite::Error> {
    fn optional_row(self) -> Result<Option<T>, Fault> {
        match self {
            Ok(v) => Ok(Some(v)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(("IO".to_string(), e.to_string())),
        }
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
    conn.execute_batch(
        "BEGIN;
         CREATE TABLE IF NOT EXISTS meta (
           key TEXT PRIMARY KEY NOT NULL,
           value TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS recent_workspaces (
           path TEXT PRIMARY KEY NOT NULL,
           opened_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS keymap (
           id INTEGER PRIMARY KEY CHECK (id = 1),
           mode TEXT NOT NULL
         );
         INSERT OR IGNORE INTO keymap(id, mode) VALUES (1, 'default');
         CREATE TABLE IF NOT EXISTS editor_state (
           workspace_path TEXT PRIMARY KEY NOT NULL,
           state_json TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS secret_index (
           name TEXT PRIMARY KEY NOT NULL,
           created_at INTEGER NOT NULL
         );
         CREATE TABLE IF NOT EXISTS providers (
           id TEXT PRIMARY KEY NOT NULL,
           config_json TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS audit (
           id TEXT PRIMARY KEY NOT NULL,
           ts INTEGER NOT NULL,
           kind TEXT NOT NULL,
           session TEXT,
           summary TEXT NOT NULL,
           detail_json TEXT NOT NULL
         );
         COMMIT;",
    )
    .map_err(|e| ("IO".to_string(), format!("global migrate: {e}")))?;
    set_schema_version(conn)?;
    Ok(())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
