//! Project memory as plain-text files under `.gade/` (FR-MEM-002).

use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub fn memory_path(root: &Path) -> PathBuf {
    root.join(".gade").join("memory.md")
}

pub fn topic_path(root: &Path, topic: &str) -> Result<PathBuf, String> {
    if topic.is_empty()
        || topic.contains("..")
        || topic.contains('/')
        || topic.contains('\\')
        || !topic
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("invalid memory topic".into());
    }
    Ok(root
        .join(".gade")
        .join("memory")
        .join(format!("{topic}.md")))
}

pub fn get(root: &Path, topic: Option<&str>) -> Result<Value, String> {
    let path = if let Some(t) = topic {
        topic_path(root, t)?
    } else {
        memory_path(root)
    };
    match std::fs::read_to_string(&path) {
        Ok(content) => Ok(json!({
            "path": path.strip_prefix(root).unwrap_or(&path).to_string_lossy(),
            "content": content,
            "exists": true,
        })),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(json!({
            "path": path.strip_prefix(root).unwrap_or(&path).to_string_lossy(),
            "content": "",
            "exists": false,
        })),
        Err(e) => Err(e.to_string()),
    }
}

pub fn set(root: &Path, topic: Option<&str>, content: &str) -> Result<Value, String> {
    let path = if let Some(t) = topic {
        topic_path(root, t)?
    } else {
        memory_path(root)
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, content.as_bytes()).map_err(|e| e.to_string())?;
    Ok(json!({
        "path": path.strip_prefix(root).unwrap_or(&path).to_string_lossy(),
        "bytes": content.len(),
    }))
}
