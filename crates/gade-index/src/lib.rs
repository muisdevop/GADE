//! Workspace index: FTS5 full text plus a tree-sitter symbol graph.
//!
//! The crate never walks or parses on a caller's RPC thread by itself. `gade-core`
//! runs [`reconcile`] and [`upsert_file`] on a background worker. Reads
//! ([`status`], [`retrieve`], [`symbols`]) take a SQLite connection the caller owns.

mod embed;
mod extract;

pub use embed::embed_env_enabled;

use gade_platform::content_hash;
use ignore::WalkBuilder;
use rusqlite::{Connection, OptionalExtension};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub use extract::Indexer;

const MAX_FILES: usize = 20_000;
const MAX_FILE_BYTES: u64 = 512 * 1024;
const MAX_BODY_CHARS: usize = 200_000;

pub const SCHEMA_SQL: &str = "
CREATE TABLE IF NOT EXISTS index_files (
  path TEXT PRIMARY KEY NOT NULL,
  hash TEXT NOT NULL,
  mtime INTEGER NOT NULL,
  bytes INTEGER NOT NULL,
  fts_rowid INTEGER,
  lang TEXT NOT NULL,
  indexed_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS index_symbols (
  path TEXT NOT NULL,
  name TEXT NOT NULL,
  kind TEXT NOT NULL,
  start_line INTEGER NOT NULL,
  end_line INTEGER NOT NULL,
  parent TEXT
);
CREATE INDEX IF NOT EXISTS idx_symbols_name ON index_symbols(name);
CREATE INDEX IF NOT EXISTS idx_symbols_path ON index_symbols(path);
CREATE TABLE IF NOT EXISTS index_edges (
  from_path TEXT NOT NULL,
  to_name TEXT NOT NULL,
  kind TEXT NOT NULL,
  line INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_edges_to ON index_edges(to_name);
CREATE INDEX IF NOT EXISTS idx_edges_from ON index_edges(from_path);
CREATE TABLE IF NOT EXISTS index_meta (
  key TEXT PRIMARY KEY NOT NULL,
  value TEXT NOT NULL
);
CREATE VIRTUAL TABLE IF NOT EXISTS index_fts USING fts5(
  path UNINDEXED,
  name,
  body,
  tokenize = \"unicode61 tokenchars '_'\"
);
";

pub fn apply_schema(conn: &Connection) -> Result<(), String> {
    if let Some(sql) = fts_create_sql(conn) {
        if !fts_has_name_column(&sql) {
            // One-time upgrade: the name column is what BM25 weights. Wipe the
            // derived tables so the next reconcile does not skip files whose
            // content hash is unchanged but missing from the new FTS.
            conn.execute_batch(
                "DROP TABLE IF EXISTS index_fts;
                 DELETE FROM index_files;
                 DELETE FROM index_symbols;
                 DELETE FROM index_edges;",
            )
            .map_err(|e| format!("upgrade index fts: {e}"))?;
            let _ = meta_set(conn, "state", "idle");
            let _ = meta_set(conn, "cursor", "");
        }
    }
    conn.execute_batch(SCHEMA_SQL)
        .map_err(|e| format!("index schema: {e}"))
}

fn fts_create_sql(conn: &Connection) -> Option<String> {
    conn.query_row(
        "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'index_fts'",
        [],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
}

fn fts_has_name_column(sql: &str) -> bool {
    sql.split('(')
        .nth(1)
        .and_then(|rest| rest.split(')').next())
        .map(|cols| {
            cols.split(',').any(|col| {
                let col = col.trim();
                col == "name" || col.starts_with("name ")
            })
        })
        .unwrap_or(false)
}

pub fn syntax_diagnostics(rel: &str, src: &str) -> Vec<Value> {
    extract::syntax_diagnostics(rel, src)
        .into_iter()
        .map(|d| {
            json!({
                "path": rel.replace('\\', "/"),
                "line": d.line,
                "col": d.col,
                "kind": d.kind,
                "message": d.message,
                "source": "tree-sitter",
            })
        })
        .collect()
}

pub fn reconcile(
    indexer: &mut Indexer,
    conn: &Connection,
    root: &Path,
    excludes: &[String],
    force_full: bool,
    progress: &mut dyn FnMut(u32, u32, &str),
) -> Result<Value, String> {
    apply_schema(conn)?;
    let files = list_files(root, excludes);
    let total = files.len() as u32;
    let state = meta_get(conn, "state").unwrap_or_default();
    let mode = meta_get(conn, "mode").unwrap_or_default();
    let cursor = meta_get(conn, "cursor").unwrap_or_default();
    let resume_full = !force_full && state == "running" && mode == "full" && !cursor.is_empty();
    if force_full || (state == "running" && mode == "full" && cursor.is_empty()) {
        clear_index(conn)?;
    }
    let full = force_full || resume_full || (state == "running" && mode == "full");
    if full {
        meta_set(conn, "mode", "full")?;
    } else {
        meta_set(conn, "mode", "sweep")?;
    }
    meta_set(conn, "state", "running")?;
    meta_set(conn, "error", "")?;
    meta_set(conn, "files_total", &total.to_string())?;
    let known = load_hashes(conn)?;
    let mut done = 0u32;
    for path in &files {
        if resume_full && path.as_str() <= cursor.as_str() {
            done += 1;
            continue;
        }
        let unchanged = !full && known.get(path).is_some_and(|h| file_hash(root, path).as_ref() == Some(h));
        if !unchanged {
            upsert_file(indexer, conn, root, path)?;
        }
        done += 1;
        if full {
            meta_set(conn, "cursor", path)?;
        }
        if done == 1 || done == total || done % 25 == 0 {
            meta_set(conn, "files_done", &done.to_string())?;
            progress(done, total, path);
        }
    }
    let keep: HashSet<&str> = files.iter().map(String::as_str).collect();
    let existing = load_paths(conn)?;
    for path in existing {
        if !keep.contains(path.as_str()) {
            remove_path(conn, &path)?;
        }
    }
    meta_set(conn, "files_done", &done.to_string())?;
    meta_set(conn, "files_total", &total.to_string())?;
    meta_set(conn, "cursor", "")?;
    meta_set(conn, "state", "ready")?;
    meta_set(conn, "mode", "ready")?;
    let summary = status(conn)?;
    progress(done, total, "");
    Ok(summary)
}

pub fn upsert_file(
    indexer: &mut Indexer,
    conn: &Connection,
    root: &Path,
    rel: &str,
) -> Result<(), String> {
    apply_schema(conn)?;
    let rel = rel.replace('\\', "/");
    if rel.is_empty() || is_sensitive_path(&rel) || skip_extension(&rel) {
        remove_path(conn, &rel)?;
        return Ok(());
    }
    let full = root.join(PathBuf::from(&rel));
    if !full.is_file() {
        remove_path(conn, &rel)?;
        return Ok(());
    }
    let meta = std::fs::metadata(&full).map_err(|e| format!("stat {rel}: {e}"))?;
    if meta.len() > MAX_FILE_BYTES {
        remove_path(conn, &rel)?;
        record_skipped(conn, &rel, &meta)?;
        return Ok(());
    }
    let bytes = std::fs::read(&full).map_err(|e| format!("read {rel}: {e}"))?;
    let hash = content_hash(&bytes);
    if let Some(prev) = hash_of(conn, &rel)? {
        if prev == hash {
            return Ok(());
        }
    }
    let binary = bytes.iter().take(8192).any(|b| *b == 0);
    let text = if binary {
        String::new()
    } else {
        String::from_utf8(bytes.clone()).unwrap_or_default()
    };
    let extracted = if text.is_empty() {
        extract::Extracted {
            lang: if binary { "binary" } else { "text" },
            symbols: Vec::new(),
            edges: Vec::new(),
        }
    } else {
        indexer.extract(&rel, &text)
    };
    let body: String = text.chars().take(MAX_BODY_CHARS).collect();
    let body = redact_secrets(&body);
    write_file_row(
        conn,
        FileRow {
            rel: &rel,
            hash: &hash,
            full: &full,
            bytes: meta.len(),
            lang: extracted.lang,
            body: &body,
            extracted: &extracted,
        },
    )?;
    Ok(())
}

pub fn mark_ready(conn: &Connection) -> Result<(), String> {
    meta_set(conn, "state", "ready")?;
    meta_set(conn, "error", "")?;
    Ok(())
}

pub fn mark_error(conn: &Connection, err: &str) -> Result<(), String> {
    let err: String = err.chars().take(400).collect();
    meta_set(conn, "state", "error")?;
    meta_set(conn, "error", &err)?;
    Ok(())
}

pub fn status(conn: &Connection) -> Result<Value, String> {
    let state = meta_get(conn, "state").unwrap_or_else(|| "idle".into());
    let files_done = meta_get(conn, "files_done")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let files_total = meta_get(conn, "files_total")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    let symbols: i64 = conn
        .query_row("SELECT COUNT(*) FROM index_symbols", [], |r| r.get(0))
        .unwrap_or(0);
    let edges: i64 = conn
        .query_row("SELECT COUNT(*) FROM index_edges", [], |r| r.get(0))
        .unwrap_or(0);
    let files: i64 = conn
        .query_row("SELECT COUNT(*) FROM index_files", [], |r| r.get(0))
        .unwrap_or(0);
    let error = meta_get(conn, "error").filter(|s| !s.is_empty());
    Ok(json!({
        "state": state,
        "ready": state == "ready",
        "files": files,
        "files_done": files_done,
        "files_total": files_total,
        "symbols": symbols,
        "edges": edges,
        "error": error,
    }))
}

pub fn symbols(
    conn: &Connection,
    path: Option<&str>,
    query: Option<&str>,
    limit: usize,
) -> Result<Vec<Value>, String> {
    let limit = limit.clamp(1, 500) as i64;
    let mut sql = String::from(
        "SELECT path, name, kind, start_line, end_line, parent FROM index_symbols WHERE 1=1",
    );
    let mut values: Vec<String> = Vec::new();
    if let Some(path) = path {
        if !path.is_empty() {
            sql.push_str(" AND path = ?");
            values.push(path.replace('\\', "/"));
        }
    }
    if let Some(query) = query {
        let q = query.trim();
        if !q.is_empty() {
            sql.push_str(" AND name LIKE ? ESCAPE '\\'");
            values.push(like_contains(q));
        }
    }
    sql.push_str(" ORDER BY path, start_line LIMIT ?");
    let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
    let mut params: Vec<&dyn rusqlite::ToSql> = values.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
    params.push(&limit);
    let rows = stmt
        .query_map(params.as_slice(), row_symbol)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn definition(conn: &Connection, name: &str) -> Result<Vec<Value>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT path, name, kind, start_line, end_line, parent FROM index_symbols
             WHERE lower(name) = lower(?1)
             ORDER BY path, start_line LIMIT 50",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([name], row_symbol)
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn references(conn: &Connection, name: &str) -> Result<Vec<Value>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT from_path, to_name, kind, line FROM index_edges
             WHERE lower(to_name) = lower(?1)
             ORDER BY from_path, line LIMIT 200",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([name], |r| {
            Ok(json!({
                "path": r.get::<_, String>(0)?,
                "name": r.get::<_, String>(1)?,
                "kind": r.get::<_, String>(2)?,
                "line": r.get::<_, i64>(3)?,
            }))
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

/// Hybrid rank: BM25 lexical + symbol-name overlap + call/import expansion + recency.
/// Character n-grams are included only when `GADE_EMBEDDINGS` is set.
pub fn retrieve(conn: &Connection, query: &str, limit: usize) -> Result<Vec<Value>, String> {
    retrieve_with(conn, query, limit, embed_env_enabled())
}

/// Same ranker as [`retrieve`], with the n-gram scorer forced on or off.
pub fn retrieve_with(
    conn: &Connection,
    query: &str,
    limit: usize,
    semantic: bool,
) -> Result<Vec<Value>, String> {
    let limit = limit.clamp(1, 50);
    let mut hits: HashMap<(String, i64), Hit> = HashMap::new();
    if let Some(expr) = match_expr(query) {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT path, bm25(index_fts, 1.0, 8.0, 1.0) FROM index_fts
             WHERE index_fts MATCH ?1 ORDER BY bm25(index_fts, 1.0, 8.0, 1.0) LIMIT 30",
        ) {
            if let Ok(rows) = stmt.query_map([expr.as_str()], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?))
            }) {
                for (rank, row) in rows.enumerate() {
                    let Ok((path, _bm)) = row else { continue };
                    if is_sensitive_path(&path) {
                        continue;
                    }
                    let score = 0.6 / (rank as f64 + 1.0);
                    merge(&mut hits, path, 1, score, "fts");
                }
            }
        }
    }
    for token in query_tokens(query) {
        if token.len() < 3 {
            continue;
        }
        let found = symbols(conn, None, Some(&token), 40).unwrap_or_default();
        for sym in found {
            let path = sym["path"].as_str().unwrap_or("").to_string();
            if path.is_empty() || is_sensitive_path(&path) {
                continue;
            }
            let line = sym["start_line"].as_i64().unwrap_or(1);
            let name = sym["name"].as_str().unwrap_or("");
            let exact = name.eq_ignore_ascii_case(&token);
            let score = if exact { 0.35 } else { 0.2 };
            merge(&mut hits, path.clone(), line, score, "symbol");
            if exact {
                if let Ok(refs) = references(conn, name) {
                    for edge in refs.into_iter().take(12) {
                        let ep = edge["path"].as_str().unwrap_or("").to_string();
                        if ep.is_empty() || is_sensitive_path(&ep) {
                            continue;
                        }
                        let el = edge["line"].as_i64().unwrap_or(1);
                        merge(&mut hits, ep, el, 0.15, "graph");
                    }
                }
            }
        }
    }
    if semantic {
        fuse_char_ngrams(conn, query, &mut hits)?;
    }
    apply_recency(conn, &mut hits)?;
    let mut ranked: Vec<Hit> = hits.into_values().collect();
    ranked.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.path.cmp(&b.path))
            .then_with(|| a.line.cmp(&b.line))
    });
    ranked.truncate(limit);
    let mut out = Vec::new();
    let mut bodies: HashMap<String, Vec<String>> = HashMap::new();
    for hit in ranked {
        let lines = bodies
            .entry(hit.path.clone())
            .or_insert_with(|| body_lines(conn, &hit.path));
        let sym = symbol_covering(conn, &hit.path, hit.line);
        let start = sym
            .as_ref()
            .and_then(|s| s["start_line"].as_i64())
            .unwrap_or(hit.line);
        let end = sym
            .as_ref()
            .and_then(|s| s["end_line"].as_i64())
            .unwrap_or(start);
        let name = sym
            .as_ref()
            .and_then(|s| s["name"].as_str())
            .map(str::to_string);
        let snippet = snippet_at(conn, &hit.path, hit.line, query);
        let signature = signature_window(lines, start, end);
        let signature = if signature.is_empty() {
            snippet.clone()
        } else {
            signature
        };
        let related = related_signatures(conn, &hit.path, name.as_deref(), start, &mut bodies);
        out.push(json!({
            "path": hit.path,
            "line": hit.line,
            "start_line": start,
            "end_line": end,
            "name": name,
            "score": (hit.score * 1000.0).round() / 1000.0,
            "reasons": hit.reasons,
            "snippet": snippet,
            "signature": signature,
            "related": related,
        }));
    }
    Ok(out)
}

const RELATED_CAP: usize = 4;

fn body_lines(conn: &Connection, path: &str) -> Vec<String> {
    let body: Option<String> = conn
        .query_row(
            "SELECT body FROM index_fts WHERE path = ?1 LIMIT 1",
            [path],
            |r| r.get(0),
        )
        .ok();
    body.map(|b| b.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

fn signature_window(lines: &[String], start: i64, end: i64) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let s = (start.max(1) as usize).saturating_sub(1).min(lines.len() - 1);
    let last = (end.max(start) as usize).saturating_sub(1).min(lines.len() - 1);
    let last = last.min(s + 2);
    let text = lines[s..=last].join(" ");
    let text: String = text.chars().take(360).collect();
    redact_secrets(text.trim())
}

fn symbol_covering(conn: &Connection, path: &str, line: i64) -> Option<Value> {
    let syms = symbols(conn, Some(path), None, 400).ok()?;
    let mut best: Option<Value> = None;
    let mut best_span = i64::MAX;
    for sym in syms {
        let start = sym["start_line"].as_i64().unwrap_or(0);
        let end = sym["end_line"].as_i64().unwrap_or(start);
        if line >= start && line <= end {
            let span = (end - start).max(0);
            if span < best_span {
                best_span = span;
                best = Some(sym);
            }
        }
    }
    best
}

fn related_signatures(
    conn: &Connection,
    path: &str,
    self_name: Option<&str>,
    around: i64,
    bodies: &mut HashMap<String, Vec<String>>,
) -> Vec<Value> {
    let mut edges: Vec<(String, String, i64)> = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT to_name, kind, line FROM index_edges WHERE from_path = ?1 ORDER BY line LIMIT 24",
    ) {
        if let Ok(rows) = stmt.query_map([path], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        }) {
            for row in rows.flatten() {
                edges.push(row);
            }
        }
    }
    edges.sort_by_key(|(_, _, line)| (line - around).abs());
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    if let Some(self_name) = self_name {
        seen.insert(self_name.to_ascii_lowercase());
    }
    for (to_name, kind, _line) in edges {
        if out.len() >= RELATED_CAP {
            break;
        }
        let key = to_name.to_ascii_lowercase();
        if !seen.insert(key) {
            continue;
        }
        if let Some(row) = signature_for_name(conn, &to_name, kind, bodies) {
            out.push(row);
        }
    }
    if out.len() < RELATED_CAP {
        if let Ok(syms) = symbols(conn, Some(path), None, 20) {
            for sym in syms {
                if out.len() >= RELATED_CAP {
                    break;
                }
                let name = sym["name"].as_str().unwrap_or("");
                if name.is_empty() || !seen.insert(name.to_ascii_lowercase()) {
                    continue;
                }
                let start = sym["start_line"].as_i64().unwrap_or(1);
                let end = sym["end_line"].as_i64().unwrap_or(start);
                let lines = bodies
                    .entry(path.to_string())
                    .or_insert_with(|| body_lines(conn, path));
                out.push(json!({
                    "name": name,
                    "kind": sym["kind"].as_str().unwrap_or("symbol"),
                    "path": path,
                    "line": start,
                    "signature": signature_window(lines, start, end),
                }));
            }
        }
    }
    out
}

fn signature_for_name(
    conn: &Connection,
    name: &str,
    edge_kind: String,
    bodies: &mut HashMap<String, Vec<String>>,
) -> Option<Value> {
    let defs = definition(conn, name).ok()?;
    let def = defs.first()?;
    let path = def["path"].as_str()?.to_string();
    if is_sensitive_path(&path) {
        return None;
    }
    let start = def["start_line"].as_i64().unwrap_or(1);
    let end = def["end_line"].as_i64().unwrap_or(start);
    let lines = bodies
        .entry(path.clone())
        .or_insert_with(|| body_lines(conn, &path));
    Some(json!({
        "name": name,
        "kind": def["kind"].as_str().unwrap_or(edge_kind.as_str()),
        "path": path,
        "line": start,
        "signature": signature_window(lines, start, end),
    }))
}

pub fn is_sensitive_path(rel: &str) -> bool {
    let name = rel.rsplit(['/', '\\']).next().unwrap_or(rel);
    let lower = name.to_ascii_lowercase();
    if lower == ".env"
        || lower.starts_with(".env.")
        || lower == ".envrc"
        || lower.ends_with(".pem")
        || lower.ends_with(".key")
        || lower == "id_rsa"
        || lower == "id_dsa"
        || lower == "id_ed25519"
        || lower == "credentials.json"
        || lower == "secrets.json"
        || lower.ends_with(".pfx")
        || lower.ends_with(".p12")
        || lower == ".ds_store"
        || lower == "thumbs.db"
    {
        return true;
    }
    rel.split(['/', '\\']).any(|s| {
        let s = s.to_ascii_lowercase();
        matches!(
            s.as_str(),
            ".git"
                | "target"
                | "node_modules"
                | "dist"
                | "__pycache__"
                | ".next"
                | "coverage"
                | "secrets"
                | ".secrets"
        )
    })
}

pub fn redact_secrets(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for line in input.split_inclusive('\n') {
        let lower = line.to_ascii_lowercase();
        if let Some(idx) = secret_assign_index(&lower) {
            let byte_idx = char_to_byte(line, idx);
            out.push_str(&line[..byte_idx]);
            out.push_str("***");
            if line.ends_with('\n') {
                out.push('\n');
            }
        } else {
            out.push_str(line);
        }
    }
    out
}

struct Hit {
    path: String,
    line: i64,
    score: f64,
    reasons: Vec<String>,
}

fn merge(hits: &mut HashMap<(String, i64), Hit>, path: String, line: i64, score: f64, reason: &str) {
    let key = (path.clone(), line);
    let entry = hits.entry(key).or_insert_with(|| Hit {
        path,
        line,
        score: 0.0,
        reasons: Vec::new(),
    });
    entry.score += score;
    if !entry.reasons.iter().any(|r| r == reason) {
        entry.reasons.push(reason.to_string());
    }
}

fn fuse_char_ngrams(
    conn: &Connection,
    query: &str,
    hits: &mut HashMap<(String, i64), Hit>,
) -> Result<(), String> {
    let query = query.trim();
    if query.chars().count() < 3 {
        return Ok(());
    }
    let mut stmt = conn
        .prepare("SELECT path, body FROM index_fts LIMIT 40")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?;
    for row in rows {
        let (path, body) = row.map_err(|e| e.to_string())?;
        if is_sensitive_path(&path) {
            continue;
        }
        let sample: String = body.chars().take(12_000).collect();
        let score = embed::cosine_ngram(query, &sample);
        if score < 0.2 {
            continue;
        }
        let line = best_ngram_line(&sample, query);
        merge(hits, path, line, 0.45 * score, "ngram");
    }
    Ok(())
}

fn best_ngram_line(body: &str, query: &str) -> i64 {
    let mut best_line = 1i64;
    let mut best = 0.0;
    for (index, line) in body.lines().take(80).enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let score = embed::cosine_ngram(query, line);
        if score > best {
            best = score;
            best_line = (index as i64) + 1;
        }
    }
    best_line
}

fn apply_recency(conn: &Connection, hits: &mut HashMap<(String, i64), Hit>) -> Result<(), String> {
    if hits.is_empty() {
        return Ok(());
    }
    let mut stmt = conn
        .prepare("SELECT path, indexed_at FROM index_files")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        .map_err(|e| e.to_string())?;
    let mut times: HashMap<String, i64> = HashMap::new();
    let mut min_t = i64::MAX;
    let mut max_t = i64::MIN;
    for row in rows {
        let (path, ts) = row.map_err(|e| e.to_string())?;
        min_t = min_t.min(ts);
        max_t = max_t.max(ts);
        times.insert(path, ts);
    }
    let span = (max_t - min_t).max(1) as f64;
    for hit in hits.values_mut() {
        if let Some(ts) = times.get(&hit.path) {
            let norm = (*ts - min_t) as f64 / span;
            hit.score += 0.15 * norm;
            if !hit.reasons.iter().any(|r| r == "recency") {
                hit.reasons.push("recency".into());
            }
        }
    }
    Ok(())
}

fn snippet_at(conn: &Connection, path: &str, line: i64, query: &str) -> String {
    let root_hint = conn;
    let _ = root_hint;
    // Body lives in FTS; fall back to the indexed body so retrieve does not need the workspace root.
    let body: Option<String> = conn
        .query_row(
            "SELECT body FROM index_fts WHERE path = ?1 LIMIT 1",
            [path],
            |r| r.get(0),
        )
        .ok();
    let Some(body) = body else {
        return String::new();
    };
    let lines: Vec<&str> = body.lines().collect();
    let idx = if line <= 1 { 0 } else { (line as usize).saturating_sub(1) };
    let mut chosen = lines.get(idx).copied().unwrap_or("");
    if chosen.is_empty() {
        let needle = query_tokens(query).into_iter().find(|t| t.len() >= 3);
        if let Some(needle) = needle {
            if let Some(found) = lines.iter().find(|l| l.to_ascii_lowercase().contains(&needle.to_ascii_lowercase())) {
                chosen = found;
            }
        }
    }
    let snippet: String = chosen.chars().take(180).collect();
    redact_secrets(snippet.trim())
}

fn list_files(root: &Path, excludes: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut builder = WalkBuilder::new(root);
    let root_buf = root.to_path_buf();
    let excludes_owned = excludes.to_vec();
    builder
        .hidden(false)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(false)
        .parents(true)
        .require_git(false)
        .follow_links(false)
        .filter_entry(move |entry| {
            if entry.depth() == 0 {
                return true;
            }
            let name = entry.file_name().to_string_lossy();
            let rel = rel_of(&root_buf, entry.path());
            if is_sensitive_path(&rel) {
                return false;
            }
            if gadeignored(&root_buf, &rel) {
                return false;
            }
            !excludes_owned.iter().any(|p| {
                p == name.as_ref() || p == rel.as_str() || rel.starts_with(&format!("{p}/"))
            })
        });
    for item in builder.build() {
        let Ok(item) = item else { continue };
        if !item.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let rel = rel_of(root, item.path());
        if rel.is_empty() || is_sensitive_path(&rel) || skip_extension(&rel) {
            continue;
        }
        out.push(rel);
        if out.len() >= MAX_FILES {
            break;
        }
    }
    out.sort();
    out
}

fn rel_of(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn gadeignored(root: &Path, rel: &str) -> bool {
    let parts: Vec<&str> = rel.split('/').collect();
    for i in 0..parts.len() {
        let dir = if i == 0 {
            root.to_path_buf()
        } else {
            root.join(parts[..i].join("/"))
        };
        let ignore_file = dir.join(".gadeignore");
        let Ok(text) = std::fs::read_to_string(&ignore_file) else {
            continue;
        };
        let target = parts[i..].join("/");
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line == target || line == parts[i] || simple_glob(line, &target) || simple_glob(line, parts[i]) {
                return true;
            }
        }
    }
    false
}

fn simple_glob(pattern: &str, name: &str) -> bool {
    if let Some(stem) = pattern.strip_prefix('*') {
        return name.ends_with(stem);
    }
    if let Some(stem) = pattern.strip_suffix('*') {
        return name.starts_with(stem);
    }
    false
}

fn skip_extension(rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    const SKIP: &[&str] = &[
        ".png", ".jpg", ".jpeg", ".gif", ".webp", ".ico", ".exe", ".dll", ".pdb", ".obj", ".o",
        ".a", ".lib", ".so", ".dylib", ".wasm", ".bin", ".zip", ".gz", ".pdf", ".woff", ".woff2",
        ".ttf", ".sqlite", ".db", ".pyc", ".pyo",
    ];
    SKIP.iter().any(|ext| lower.ends_with(ext))
}

fn file_hash(root: &Path, rel: &str) -> Option<String> {
    let bytes = std::fs::read(root.join(rel)).ok()?;
    Some(content_hash(&bytes))
}

fn load_hashes(conn: &Connection) -> Result<HashMap<String, String>, String> {
    let mut stmt = conn
        .prepare("SELECT path, hash FROM index_files")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| e.to_string())?;
    let mut map = HashMap::new();
    for row in rows {
        let (p, h) = row.map_err(|e| e.to_string())?;
        map.insert(p, h);
    }
    Ok(map)
}

fn load_paths(conn: &Connection) -> Result<Vec<String>, String> {
    let mut stmt = conn
        .prepare("SELECT path FROM index_files")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

fn hash_of(conn: &Connection, path: &str) -> Result<Option<String>, String> {
    conn.query_row("SELECT hash FROM index_files WHERE path = ?1", [path], |r| r.get(0))
        .optional()
        .map_err(|e| e.to_string())
}

fn clear_index(conn: &Connection) -> Result<(), String> {
    conn.execute("DELETE FROM index_symbols", [])
        .map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM index_edges", [])
        .map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM index_files", [])
        .map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM index_fts", [])
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn remove_path(conn: &Connection, path: &str) -> Result<(), String> {
    if let Some(rowid) = conn
        .query_row(
            "SELECT fts_rowid FROM index_files WHERE path = ?1",
            [path],
            |r| r.get::<_, Option<i64>>(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .flatten()
    {
        conn.execute("DELETE FROM index_fts WHERE rowid = ?1", [rowid])
            .map_err(|e| e.to_string())?;
    } else {
        let _ = conn.execute("DELETE FROM index_fts WHERE path = ?1", [path]);
    }
    conn.execute("DELETE FROM index_symbols WHERE path = ?1", [path])
        .map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM index_edges WHERE from_path = ?1", [path])
        .map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM index_files WHERE path = ?1", [path])
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn record_skipped(conn: &Connection, rel: &str, meta: &std::fs::Metadata) -> Result<(), String> {
    let mtime = mtime_ms_meta(meta);
    conn.execute(
        "INSERT INTO index_files(path, hash, mtime, bytes, fts_rowid, lang, indexed_at)
         VALUES (?1, '', ?2, ?3, NULL, 'skipped', ?4)
         ON CONFLICT(path) DO UPDATE SET
           hash = excluded.hash,
           mtime = excluded.mtime,
           bytes = excluded.bytes,
           lang = 'skipped',
           indexed_at = excluded.indexed_at",
        rusqlite::params![rel, mtime, meta.len() as i64, now_ms()],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn index_name_text(rel: &str) -> String {
    let file = rel.rsplit(['/', '\\']).next().unwrap_or(rel);
    let stem = file.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(file);
    if stem.is_empty() || stem == file {
        file.to_string()
    } else {
        format!("{file} {stem}")
    }
}

struct FileRow<'a> {
    rel: &'a str,
    hash: &'a str,
    full: &'a Path,
    bytes: u64,
    lang: &'a str,
    body: &'a str,
    extracted: &'a extract::Extracted,
}

fn write_file_row(conn: &Connection, row: FileRow<'_>) -> Result<(), String> {
    let FileRow {
        rel,
        hash,
        full,
        bytes,
        lang,
        body,
        extracted,
    } = row;
    remove_path(conn, rel)?;
    let name = index_name_text(rel);
    conn.execute(
        "INSERT INTO index_fts(path, name, body) VALUES (?1, ?2, ?3)",
        rusqlite::params![rel, name, body],
    )
    .map_err(|e| format!("fts insert {rel}: {e}"))?;
    let rowid = conn.last_insert_rowid();
    let mtime = std::fs::metadata(full)
        .ok()
        .map(|m| mtime_ms_meta(&m))
        .unwrap_or(0);
    conn.execute(
        "INSERT INTO index_files(path, hash, mtime, bytes, fts_rowid, lang, indexed_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        rusqlite::params![rel, hash, mtime, bytes as i64, rowid, lang, now_ms()],
    )
    .map_err(|e| e.to_string())?;
    for sym in &extracted.symbols {
        conn.execute(
            "INSERT INTO index_symbols(path, name, kind, start_line, end_line, parent)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![rel, sym.name, sym.kind, sym.start_line, sym.end_line, sym.parent],
        )
        .map_err(|e| e.to_string())?;
    }
    for edge in &extracted.edges {
        conn.execute(
            "INSERT INTO index_edges(from_path, to_name, kind, line) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![rel, edge.to_name, edge.kind, edge.line],
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn row_symbol(r: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({
        "path": r.get::<_, String>(0)?,
        "name": r.get::<_, String>(1)?,
        "kind": r.get::<_, String>(2)?,
        "start_line": r.get::<_, i64>(3)?,
        "end_line": r.get::<_, i64>(4)?,
        "parent": r.get::<_, Option<String>>(5)?,
    }))
}

fn meta_get(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value FROM index_meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()
        .ok()
        .flatten()
}

fn meta_set(conn: &Connection, key: &str, value: &str) -> Result<(), String> {
    conn.execute(
        "INSERT INTO index_meta(key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        rusqlite::params![key, value],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn mtime_ms_meta(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn query_tokens(query: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    for c in query.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            cur.push(c);
        } else if !cur.is_empty() {
            tokens.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    tokens.truncate(12);
    tokens
}

fn match_expr(query: &str) -> Option<String> {
    let tokens = query_tokens(query);
    if tokens.is_empty() {
        return None;
    }
    Some(
        tokens
            .into_iter()
            .map(|t| format!("\"{t}\""))
            .collect::<Vec<_>>()
            .join(" OR "),
    )
}

fn like_contains(query: &str) -> String {
    let mut s = String::from("%");
    for c in query.chars() {
        if c == '%' || c == '_' || c == '\\' {
            s.push('\\');
        }
        s.push(c);
    }
    s.push('%');
    s
}

fn secret_assign_index(lower_line: &str) -> Option<usize> {
    const KEYS: &[&str] = &[
        "api_key",
        "apikey",
        "api-key",
        "secret",
        "password",
        "token",
        "authorization",
    ];
    for key in KEYS {
        if let Some(pos) = lower_line.find(key) {
            let rest = &lower_line[pos + key.len()..];
            let rest_trim = rest.trim_start();
            if rest_trim.starts_with('=') || rest_trim.starts_with(':') {
                let lead = rest.len() - rest_trim.len();
                let after = pos + key.len() + lead + 1;
                return Some(after);
            }
        }
    }
    None
}

fn char_to_byte(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(i, _)| i)
        .unwrap_or(s.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_tree() -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "gade-index-{}-{}",
            std::process::id(),
            now_ms()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("src")).unwrap();
        dir
    }

    #[test]
    fn hybrid_retrieve_skips_env_and_expands_calls() {
        let dir = temp_tree();
        fs::write(
            dir.join("src/a.rs"),
            "fn hybrid_marker_alpha() {}\n",
        )
        .unwrap();
        fs::write(
            dir.join("src/b.rs"),
            "fn uses() { hybrid_marker_alpha(); }\n",
        )
        .unwrap();
        fs::write(dir.join(".env"), "API_KEY=supersecretvalue\n").unwrap();
        fs::write(dir.join("notes.txt"), "plain_text_marker lives here\n").unwrap();
        fs::write(dir.join(".gadeignore"), "*.log\n").unwrap();
        fs::write(dir.join("skip.log"), "should_not_index_log\n").unwrap();
        fs::create_dir_all(dir.join("secrets")).unwrap();
        fs::write(dir.join("secrets/keys.txt"), "secret_marker_should_not_index\n").unwrap();
        fs::create_dir_all(dir.join("__pycache__")).unwrap();
        fs::write(dir.join("__pycache__/a.py"), "def pycache_marker():\n    pass\n").unwrap();
        fs::write(dir.join("src/unique_filename_token.rs"), "fn other() {}\n").unwrap();

        let conn = Connection::open_in_memory().unwrap();
        let mut ix = Indexer::new().unwrap();
        let summary = reconcile(&mut ix, &conn, &dir, &[], false, &mut |_, _, _| {}).unwrap();
        assert_eq!(summary["ready"], true);
        let syms = symbols(&conn, Some("src/a.rs"), None, 20).unwrap();
        assert!(syms.iter().any(|s| s["name"] == "hybrid_marker_alpha"));
        let defs = definition(&conn, "hybrid_marker_alpha").unwrap();
        assert_eq!(defs[0]["path"], "src/a.rs");
        let refs = references(&conn, "hybrid_marker_alpha").unwrap();
        assert!(
            refs.iter().any(|r| r["path"] == "src/b.rs" && r["kind"] == "call"),
            "{refs:?}"
        );
        let hits = retrieve(&conn, "hybrid_marker_alpha", 10).unwrap();
        let paths: Vec<&str> = hits.iter().filter_map(|h| h["path"].as_str()).collect();
        assert!(paths.contains(&"src/a.rs"), "{hits:?}");
        assert!(paths.contains(&"src/b.rs"), "{hits:?}");
        assert!(hits.iter().any(|h| {
            h["reasons"]
                .as_array()
                .map(|a| a.iter().any(|r| r == "symbol" || r == "graph" || r == "fts"))
                .unwrap_or(false)
        }));
        let def = hits.iter().find(|h| h["path"] == "src/a.rs").expect("def hit");
        assert!(
            def["signature"].as_str().unwrap_or("").contains("hybrid_marker_alpha"),
            "{def:?}"
        );
        assert!(def["start_line"].as_i64().unwrap_or(0) >= 1);
        assert!(def["related"].as_array().unwrap().len() <= 4);
        let caller = hits.iter().find(|h| h["path"] == "src/b.rs").expect("caller hit");
        assert!(
            caller["related"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["name"] == "hybrid_marker_alpha"),
            "{caller:?}"
        );
        let by_name = retrieve(&conn, "unique_filename_token", 5).unwrap();
        assert!(
            by_name.iter().any(|h| h["path"] == "src/unique_filename_token.rs"),
            "{by_name:?}"
        );
        let secret = retrieve(&conn, "supersecretvalue", 10).unwrap();
        assert!(secret.is_empty(), "{secret:?}");
        let plain = retrieve(&conn, "plain_text_marker", 5).unwrap();
        assert!(plain.iter().any(|h| h["path"] == "notes.txt"), "{plain:?}");
        let logged = retrieve(&conn, "should_not_index_log", 5).unwrap();
        assert!(logged.is_empty(), "{logged:?}");
        let secret_dir = retrieve(&conn, "secret_marker_should_not_index", 5).unwrap();
        assert!(secret_dir.is_empty(), "{secret_dir:?}");
        let pyc = retrieve(&conn, "pycache_marker", 5).unwrap();
        assert!(pyc.is_empty(), "{pyc:?}");

        fs::write(dir.join("src/a.rs"), "fn hybrid_marker_alpha() {}\nfn added_later() {}\n").unwrap();
        upsert_file(&mut ix, &conn, &dir, "src/a.rs").unwrap();
        let syms = symbols(&conn, Some("src/a.rs"), Some("added_later"), 10).unwrap();
        assert!(syms.iter().any(|s| s["name"] == "added_later"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn redact_assignment() {
        let out = redact_secrets("api_key=supersecretvalue\n");
        assert!(!out.contains("supersecretvalue"));
        assert!(out.contains("api_key"));
    }
}
