//! Project-wide search. Emits hits via a callback so the transport can stream events.

use crate::ignore_walk::{build_walker, rel_from_root};
use regex::{Regex, RegexBuilder};
use std::path::Path;

pub const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct SearchParams {
    pub query: String,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub is_regex: bool,
    pub include: Option<String>,
    pub exclude: Option<String>,
}

#[derive(Debug, Clone)]
pub struct SearchHit {
    pub path: String,
    pub line: u32,
    pub column: u32,
    pub preview: String,
}

pub fn compile(params: &SearchParams) -> Result<Regex, String> {
    let mut pattern = if params.is_regex {
        params.query.clone()
    } else {
        regex::escape(&params.query)
    };
    if params.whole_word {
        pattern = format!(r"\b(?:{pattern})\b");
    }
    RegexBuilder::new(&pattern)
        .case_insensitive(!params.case_sensitive)
        .multi_line(true)
        .build()
        .map_err(|e| e.to_string())
}

fn glob_match(pattern: &str, path: &str) -> bool {
    // Minimal glob: * and ** and suffix/prefix. Good enough for M1 include/exclude.
    if pattern == path {
        return true;
    }
    if let Some(rest) = pattern.strip_prefix("**/") {
        return path.ends_with(rest)
            || path.contains(&format!("/{rest}"))
            || glob_match(rest, path);
    }
    if let Some(stem) = pattern.strip_prefix("*.") {
        return path.ends_with(&format!(".{stem}"))
            || Path::new(path)
                .extension()
                .map(|e| e == stem)
                .unwrap_or(false);
    }
    if pattern.contains('*') {
        let parts: Vec<&str> = pattern.split('*').collect();
        if parts.len() == 2 {
            return path.starts_with(parts[0]) && path.ends_with(parts[1]);
        }
    }
    path.contains(pattern)
}

fn allowed_by_globs(path: &str, include: &Option<String>, exclude: &Option<String>) -> bool {
    if let Some(ex) = exclude {
        if !ex.is_empty() && glob_match(ex, path) {
            return false;
        }
    }
    if let Some(inc) = include {
        if !inc.is_empty() {
            return glob_match(inc, path);
        }
    }
    true
}

pub fn looks_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(8000).any(|&b| b == 0)
}

pub fn run_search<F>(
    root: &Path,
    excludes: &[String],
    params: &SearchParams,
    mut on_hit: F,
) -> Result<u64, String>
where
    F: FnMut(SearchHit),
{
    let re = compile(params)?;
    let mut hits = 0u64;
    let walker = build_walker(root, excludes).build();
    for result in walker {
        let entry = match result {
            Ok(e) => e,
            Err(_) => continue,
        };
        if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let path = entry.path();
        let rel = match rel_from_root(root, path) {
            Some(r) => r,
            None => continue,
        };
        if !allowed_by_globs(&rel, &params.include, &params.exclude) {
            continue;
        }
        let meta = match std::fs::metadata(path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        if meta.len() >= MAX_FILE_BYTES {
            continue;
        }
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(_) => continue,
        };
        if looks_binary(&bytes) {
            continue;
        }
        let text = match String::from_utf8(bytes) {
            Ok(t) => t,
            Err(_) => continue,
        };
        for (line_idx, line) in text.lines().enumerate() {
            for m in re.find_iter(line) {
                hits += 1;
                on_hit(SearchHit {
                    path: rel.clone(),
                    line: (line_idx + 1) as u32,
                    column: (m.start() + 1) as u32,
                    preview: line.chars().take(200).collect(),
                });
            }
        }
    }
    Ok(hits)
}

pub fn replace_in_file(
    content: &str,
    params: &SearchParams,
    replacement: &str,
) -> Result<(String, u32), String> {
    let re = compile(params)?;
    let mut count = 0u32;
    let out = re.replace_all(content, |_: &regex::Captures| {
        count += 1;
        replacement
    });
    Ok((out.into_owned(), count))
}
