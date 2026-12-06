//! Structured git helpers (M5). Prefer porcelain with stable parsers over free-text dumps.

use serde_json::{json, Value};
use std::path::Path;
use std::process::Command;

fn git(cwd: &Path, args: &[&str]) -> Result<(i32, String, String), String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "Never")
        .output()
        .map_err(|e| format!("git spawn failed: {e}"))?;
    Ok((
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    ))
}

pub fn is_repo(cwd: &Path) -> bool {
    matches!(git(cwd, &["rev-parse", "--is-inside-work-tree"]), Ok((0, s, _)) if s.trim() == "true")
}

pub fn status(cwd: &Path) -> Result<Value, String> {
    if !is_repo(cwd) {
        return Ok(json!({ "repo": false, "files": [] }));
    }
    let (code, stdout, stderr) = git(cwd, &["status", "--porcelain=v1", "-b"])?;
    if code != 0 {
        return Err(format!("git status failed: {stderr}"));
    }
    let mut branch = String::new();
    let mut files = Vec::new();
    for line in stdout.lines() {
        if let Some(rest) = line.strip_prefix("## ") {
            branch = rest.to_string();
            continue;
        }
        if line.len() < 4 {
            continue;
        }
        let xy = &line[..2];
        let path = line[3..].to_string();
        files.push(json!({ "xy": xy, "path": path }));
    }
    Ok(json!({ "repo": true, "branch": branch, "files": files }))
}

pub fn diff(cwd: &Path, staged: bool) -> Result<Value, String> {
    if !is_repo(cwd) {
        return Ok(json!({ "repo": false, "diff": "" }));
    }
    let args: Vec<&str> = if staged {
        vec!["diff", "--cached"]
    } else {
        vec!["diff"]
    };
    let (code, stdout, stderr) = git(cwd, &args)?;
    if code != 0 {
        return Err(format!("git diff failed: {stderr}"));
    }
    let truncated = stdout.len() > 200_000;
    let body = if truncated {
        stdout.chars().take(200_000).collect::<String>()
    } else {
        stdout
    };
    Ok(json!({
        "repo": true,
        "staged": staged,
        "diff": body,
        "truncated": truncated,
    }))
}

pub fn log(cwd: &Path, limit: usize) -> Result<Value, String> {
    if !is_repo(cwd) {
        return Ok(json!({ "repo": false, "commits": [] }));
    }
    let n = limit.clamp(1, 100).to_string();
    let (code, stdout, stderr) = git(
        cwd,
        &[
            "log",
            &format!("-{n}"),
            "--pretty=format:%H%x09%an%x09%ae%x09%cI%x09%s",
        ],
    )?;
    if code != 0 {
        return Err(format!("git log failed: {stderr}"));
    }
    let mut commits = Vec::new();
    for line in stdout.lines() {
        let parts: Vec<&str> = line.splitn(5, '\t').collect();
        if parts.len() == 5 {
            commits.push(json!({
                "hash": parts[0],
                "author": parts[1],
                "email": parts[2],
                "date": parts[3],
                "subject": parts[4],
            }));
        }
    }
    Ok(json!({ "repo": true, "commits": commits }))
}

pub fn branch(cwd: &Path) -> Result<Value, String> {
    if !is_repo(cwd) {
        return Ok(json!({ "repo": false }));
    }
    let (code, stdout, stderr) = git(cwd, &["branch", "--show-current"])?;
    if code != 0 {
        return Err(format!("git branch failed: {stderr}"));
    }
    Ok(json!({ "repo": true, "branch": stdout.trim() }))
}

pub fn stage(cwd: &Path, paths: &[String]) -> Result<Value, String> {
    if !is_repo(cwd) {
        return Err("not a git repository".into());
    }
    if paths.is_empty() {
        return Err("stage needs paths".into());
    }
    let mut args = vec!["add".to_string(), "--".to_string()];
    args.extend(paths.iter().cloned());
    let arg_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let (code, _, stderr) = git(cwd, &arg_refs)?;
    if code != 0 {
        return Err(format!("git add failed: {stderr}"));
    }
    Ok(json!({ "staged": paths }))
}

pub fn commit(cwd: &Path, message: &str) -> Result<Value, String> {
    if !is_repo(cwd) {
        return Err("not a git repository".into());
    }
    if message.trim().is_empty() {
        return Err("commit message required".into());
    }
    let (code, stdout, stderr) = git(cwd, &["commit", "-m", message])?;
    if code != 0 {
        return Err(format!("git commit failed: {stderr}"));
    }
    Ok(json!({ "ok": true, "output": stdout.trim() }))
}

#[derive(Debug)]
pub enum GitFault {
    Auth(String),
    Other(String),
}

pub fn fetch(cwd: &Path) -> Result<Value, GitFault> {
    remote_op(cwd, &["fetch", "--prune"], "fetch")
}

pub fn pull(cwd: &Path) -> Result<Value, GitFault> {
    remote_op(cwd, &["pull", "--ff-only"], "pull")
}

pub fn push(cwd: &Path) -> Result<Value, GitFault> {
    remote_op(cwd, &["push"], "push")
}

pub fn blame(cwd: &Path, rel: &str) -> Result<Value, GitFault> {
    if !is_repo(cwd) {
        return Err(GitFault::Other("not a git repository".into()));
    }
    let rel = rel.replace('\\', "/");
    if rel.is_empty() || rel.contains("..") || rel.contains('\0') {
        return Err(GitFault::Other("invalid blame path".into()));
    }
    let (code, stdout, stderr) =
        git(cwd, &["blame", "--porcelain", "--", &rel]).map_err(GitFault::Other)?;
    if code != 0 {
        return Err(classify("blame", &stderr));
    }
    let mut lines = Vec::new();
    let mut author = String::new();
    let mut hash = String::new();
    let mut final_line = 0i64;
    for line in stdout.lines() {
        if let Some(text) = line.strip_prefix('\t') {
            if lines.len() < 2000 {
                lines.push(json!({
                    "line": final_line,
                    "hash": hash,
                    "author": author,
                    "text": text,
                }));
            }
            continue;
        }
        if let Some(name) = line.strip_prefix("author ") {
            author = name.to_string();
            continue;
        }
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 3
            && parts[0].chars().all(|c| c.is_ascii_hexdigit() || c == '^')
            && parts[1].chars().all(|c| c.is_ascii_digit())
            && parts[2].chars().all(|c| c.is_ascii_digit())
        {
            hash = parts[0].trim_start_matches('^').to_string();
            final_line = parts[2].parse().unwrap_or(0);
        }
    }
    Ok(json!({ "repo": true, "path": rel, "lines": lines }))
}

fn remote_op(cwd: &Path, args: &[&str], op: &str) -> Result<Value, GitFault> {
    if !is_repo(cwd) {
        return Err(GitFault::Other("not a git repository".into()));
    }
    let (code, stdout, stderr) = git(cwd, args).map_err(GitFault::Other)?;
    if code != 0 {
        return Err(classify(op, &stderr));
    }
    let output = redact_git(stdout.trim());
    Ok(json!({ "ok": true, "op": op, "output": output }))
}

fn classify(op: &str, stderr: &str) -> GitFault {
    let lower = stderr.to_lowercase();
    if lower.contains("authentication")
        || lower.contains("could not read username")
        || lower.contains("permission denied")
        || lower.contains("invalid username or password")
        || lower.contains("terminal prompts disabled")
        || lower.contains("authentication failed")
    {
        return GitFault::Auth(format!("git {op} authentication failed"));
    }
    GitFault::Other(format!("git {op} failed: {}", redact_git(stderr)))
}

pub fn redact_git(input: &str) -> String {
    let url = regex::Regex::new(r"https?://[^/\s:@]+:[^/\s@]+@").expect("url redact");
    let secret =
        regex::Regex::new(r"(?i)(token|password|secret|key)([=: ]+)\S+").expect("secret redact");
    let urls = url.replace_all(input, "https://***@");
    let scrubbed = secret.replace_all(&urls, "$1$2***");
    let trimmed = scrubbed.trim();
    if trimmed.chars().count() > 400 {
        trimmed.chars().take(400).collect()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_embedded_credentials() {
        let raw =
            "fatal: unable to access 'https://user:supersecret-token@example.invalid/repo.git'";
        let clean = redact_git(raw);
        assert!(!clean.contains("supersecret-token"));
        assert!(clean.contains("https://***@"));
    }
}
