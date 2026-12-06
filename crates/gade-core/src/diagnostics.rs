//! Parse compiler-style diagnostics (`file:line:col: kind: message`).

use serde_json::{json, Value};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diag {
    pub path: String,
    pub line: i64,
    pub col: i64,
    pub kind: String,
    pub message: String,
}

pub fn parse_diagnostics(text: &str, root: &Path) -> Vec<Diag> {
    let mut out = Vec::new();
    for line in text.lines() {
        if let Some(diag) = parse_line(line, root) {
            out.push(diag);
            if out.len() >= 500 {
                break;
            }
        }
    }
    out
}

pub fn diag_json(diag: &Diag, source: &str) -> Value {
    json!({
        "path": diag.path,
        "line": diag.line,
        "col": diag.col,
        "kind": diag.kind,
        "message": gade_index::redact_secrets(&diag.message),
        "source": source,
    })
}

fn parse_line(line: &str, root: &Path) -> Option<Diag> {
    let lower = line.to_ascii_lowercase();
    for kind in ["error", "warning", "note", "help"] {
        let pat = format!(": {kind}");
        let Some(idx) = lower.find(&pat) else {
            continue;
        };
        let head = line[..idx].trim();
        let mut message = line[idx + pat.len()..].trim();
        if let Some(rest) = message.strip_prefix(':') {
            message = rest.trim();
        }
        if let Some(rest) = message.strip_prefix('[') {
            if let Some(end) = rest.find(']') {
                message = rest[end + 1..].trim().trim_start_matches(':').trim();
            }
        }
        let Some((path, line_no, col)) = split_loc(head) else {
            continue;
        };
        if message.is_empty() || line_no < 1 {
            continue;
        }
        return Some(Diag {
            path: normalize_path(&path, root),
            line: line_no,
            col,
            kind: kind.to_string(),
            message: message.to_string(),
        });
    }
    None
}

fn split_loc(head: &str) -> Option<(String, i64, i64)> {
    let mut parts = head.rsplitn(3, ':');
    let col: i64 = parts.next()?.trim().parse().ok()?;
    let line: i64 = parts.next()?.trim().parse().ok()?;
    let path = parts.next()?.trim();
    if path.is_empty() {
        return None;
    }
    Some((path.to_string(), line, col))
}

fn normalize_path(raw: &str, root: &Path) -> String {
    let forward = raw.replace('\\', "/");
    let path = Path::new(&forward);
    if path.is_absolute() {
        if let Ok(rel) = path.strip_prefix(root) {
            return rel.to_string_lossy().replace('\\', "/");
        }
    }
    forward.trim_start_matches("./").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn parses_rustc_short_and_windows_paths() {
        let root = Path::new("D:/work");
        let text = "\
src/main.rs:1:23: error[E0308]: mismatched types
src\\lib.rs:4:5: warning: unused variable: `x`
";
        let diags = parse_diagnostics(text, root);
        assert_eq!(diags.len(), 2);
        assert_eq!(diags[0].path, "src/main.rs");
        assert_eq!(diags[0].line, 1);
        assert_eq!(diags[0].col, 23);
        assert_eq!(diags[0].kind, "error");
        assert!(diags[0].message.contains("mismatched"));
        assert_eq!(diags[1].path, "src/lib.rs");
        assert_eq!(diags[1].kind, "warning");
    }
}
