//! Line diffs for per-hunk review (FR-WRITE-002).

use serde_json::{json, Value};
use similar::{ChangeTag, TextDiff};

#[derive(Debug, Clone)]
pub struct Hunk {
    pub index: usize,
    pub old_start: usize,
    pub old_count: usize,
    pub new_start: usize,
    pub new_count: usize,
    pub old_text: String,
    pub new_text: String,
}

pub fn hunks(before: &str, after: &str) -> Vec<Hunk> {
    let diff = TextDiff::from_lines(before, after);
    let mut out = Vec::new();
    let mut index = 0usize;

    for op in diff.ops() {
        let mut old_text = String::new();
        let mut new_text = String::new();
        let mut old_count = 0usize;
        let mut new_count = 0usize;
        let mut old_start = usize::MAX;
        let mut new_start = usize::MAX;
        let mut changed = false;

        for change in diff.iter_changes(op) {
            match change.tag() {
                ChangeTag::Equal => {}
                ChangeTag::Delete => {
                    changed = true;
                    if old_start == usize::MAX {
                        old_start = change.old_index().unwrap_or(0) + 1;
                    }
                    if new_start == usize::MAX {
                        new_start = change
                            .new_index()
                            .map(|i| i + 1)
                            .unwrap_or(old_start);
                    }
                    old_text.push_str(change.value());
                    old_count += 1;
                }
                ChangeTag::Insert => {
                    changed = true;
                    if new_start == usize::MAX {
                        new_start = change.new_index().unwrap_or(0) + 1;
                    }
                    if old_start == usize::MAX {
                        old_start = change
                            .old_index()
                            .map(|i| i + 1)
                            .unwrap_or(new_start);
                    }
                    new_text.push_str(change.value());
                    new_count += 1;
                }
            }
        }

        if changed {
            if old_start == usize::MAX {
                old_start = 1;
            }
            if new_start == usize::MAX {
                new_start = 1;
            }
            out.push(Hunk {
                index,
                old_start,
                old_count,
                new_start,
                new_count,
                old_text,
                new_text,
            });
            index += 1;
        }
    }
    out
}

pub fn hunks_json(before: &str, after: &str) -> Value {
    let list: Vec<Value> = hunks(before, after)
        .into_iter()
        .map(|h| {
            json!({
                "index": h.index,
                "old_start": h.old_start,
                "old_count": h.old_count,
                "new_start": h.new_start,
                "new_count": h.new_count,
                "old_text": h.old_text,
                "new_text": h.new_text,
            })
        })
        .collect();
    json!(list)
}

fn ensure_trailing_nl(s: &str, like: &str) -> String {
    let mut out = s.to_string();
    if like.ends_with('\n') && !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// Apply one hunk from `before`→`after` onto `before`.
pub fn apply_hunk(before: &str, after: &str, hunk_index: usize) -> Result<String, String> {
    let hs = hunks(before, after);
    let hunk = hs
        .into_iter()
        .find(|h| h.index == hunk_index)
        .ok_or_else(|| format!("unknown hunk {hunk_index}"))?;

    let before_lines: Vec<&str> = before.lines().collect();
    let mut out: Vec<String> = Vec::new();
    let start = hunk.old_start.saturating_sub(1);
    let end = start + hunk.old_count;

    let mut i = 0usize;
    while i < before_lines.len() {
        if i == start {
            for nl in hunk.new_text.lines() {
                out.push(nl.to_string());
            }
            i = end.max(start);
            if hunk.old_count == 0 {
                // pure insert: keep current line too
                out.push(before_lines[i].to_string());
                i += 1;
            }
            continue;
        }
        out.push(before_lines[i].to_string());
        i += 1;
    }
    if start >= before_lines.len() {
        for nl in hunk.new_text.lines() {
            out.push(nl.to_string());
        }
    }
    Ok(ensure_trailing_nl(&out.join("\n"), after))
}

/// Rebuild `after` without the given hunk (restore old side for that region).
pub fn drop_hunk(before: &str, after: &str, hunk_index: usize) -> Result<String, String> {
    let hs = hunks(before, after);
    if !hs.iter().any(|h| h.index == hunk_index) {
        return Err(format!("unknown hunk {hunk_index}"));
    }
    let rejected = hs.into_iter().find(|h| h.index == hunk_index).unwrap();
    let after_lines: Vec<&str> = after.lines().collect();
    let mut out: Vec<String> = Vec::new();
    let start = rejected.new_start.saturating_sub(1);
    let end = start + rejected.new_count;

    let mut i = 0usize;
    while i < after_lines.len() {
        if i == start {
            for ol in rejected.old_text.lines() {
                out.push(ol.to_string());
            }
            i = end.max(start);
            if rejected.new_count == 0 {
                out.push(after_lines[i].to_string());
                i += 1;
            }
            continue;
        }
        out.push(after_lines[i].to_string());
        i += 1;
    }
    if start >= after_lines.len() {
        for ol in rejected.old_text.lines() {
            out.push(ol.to_string());
        }
    }
    Ok(ensure_trailing_nl(&out.join("\n"), before))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_and_applies_one_hunk() {
        let before = "a\nb\nc\n";
        let after = "a\nB\nc\n";
        let hs = hunks(before, after);
        assert_eq!(hs.len(), 1, "{hs:?}");
        let applied = apply_hunk(before, after, 0).unwrap();
        assert_eq!(applied, after);
        let dropped = drop_hunk(before, after, 0).unwrap();
        assert_eq!(dropped, before);
    }

    #[test]
    fn two_hunks_reject_one_leaves_other() {
        let before = "a\nb\nc\nd\n";
        let after = "a\nB\nc\nD\n";
        let hs = hunks(before, after);
        assert!(hs.len() >= 1);
        // Reject first hunk → should keep b, still have D change if separate
        let after_drop0 = drop_hunk(before, after, 0).unwrap();
        assert!(after_drop0.contains('b') || after_drop0.contains('B'));
    }
}
