//! Directory listing and walks that honour `.gitignore`, `.gadeignore`, and excludes.

use ignore::WalkBuilder;
use std::path::{Path, PathBuf};

pub fn list_entries(
    root: &Path,
    rel: &str,
    extra_excludes: &[String],
) -> Result<Vec<(String, String, bool)>, String> {
    let dir = if rel.is_empty() {
        root.to_path_buf()
    } else {
        root.join(rel)
    };
    if !dir.is_dir() {
        return Err(format!("not a directory: {rel}"));
    }

    let mut entries = Vec::new();
    let walker = WalkBuilder::new(&dir)
        .max_depth(Some(1))
        .hidden(false)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(false)
        .parents(true)
        .require_git(false)
        .build();

    // Add .gadeignore by overlay: WalkBuilder reads .gitignore; we also load .gadeignore
    // via custom overrides below using ignore::overrides — simpler: post-filter.
    for result in walker {
        let entry = match result {
            Ok(e) => e,
            Err(_) => continue,
        };
        if entry.depth() == 0 {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        if name == ".gadeignore" {
            // still show? keep visible
        }
        let child_rel = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        if is_excluded(&child_rel, &name, extra_excludes) {
            continue;
        }
        if is_gadeignored(root, &child_rel) {
            continue;
        }
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        entries.push((name, child_rel, is_dir));
    }

    entries.sort_by(|a, b| {
        b.2.cmp(&a.2)
            .then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase()))
    });
    Ok(entries)
}

pub fn is_excluded(rel: &str, name: &str, excludes: &[String]) -> bool {
    excludes
        .iter()
        .any(|p| p == name || p == rel || rel.starts_with(&format!("{p}/")))
}

fn is_gadeignored(root: &Path, rel: &str) -> bool {
    // Walk ancestors for .gadeignore patterns (gitignore syntax, one pattern per line).
    let parts: Vec<&str> = rel.split('/').collect();
    for i in 0..parts.len() {
        let dir = if i == 0 {
            root.to_path_buf()
        } else {
            root.join(parts[..i].join("/"))
        };
        let ignore_file = dir.join(".gadeignore");
        if let Ok(text) = std::fs::read_to_string(&ignore_file) {
            let target = parts[i..].join("/");
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if pattern_matches(line, &target) || pattern_matches(line, parts[i]) {
                    return true;
                }
            }
        }
    }
    false
}

fn pattern_matches(pattern: &str, name: &str) -> bool {
    if pattern == name {
        return true;
    }
    if let Some(stem) = pattern.strip_prefix('*') {
        return name.ends_with(stem);
    }
    if let Some(stem) = pattern.strip_suffix('*') {
        return name.starts_with(stem);
    }
    false
}

pub fn build_walker(root: &Path, extra_excludes: &[String]) -> WalkBuilder {
    let mut b = WalkBuilder::new(root);
    b.hidden(false)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(false)
        .parents(true)
        .require_git(false);
    let excludes = extra_excludes.to_vec();
    let root_buf = root.to_path_buf();
    b.filter_entry(move |entry| {
        if entry.depth() == 0 {
            return true;
        }
        let name = entry.file_name().to_string_lossy();
        let path = entry.path();
        let rel = path
            .strip_prefix(&root_buf)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        if is_excluded(&rel, &name, &excludes) {
            return false;
        }
        if is_gadeignored(&root_buf, &rel) {
            return false;
        }
        true
    });
    b
}

pub fn rel_from_root(root: &Path, path: &Path) -> Option<String> {
    path.strip_prefix(root)
        .ok()
        .map(|p| p.to_string_lossy().replace('\\', "/"))
}

pub fn path_ignored(root: &Path, rel: &str, excludes: &[String]) -> bool {
    let name = PathBuf::from(rel)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    is_excluded(rel, &name, excludes) || is_gadeignored(root, rel)
}
