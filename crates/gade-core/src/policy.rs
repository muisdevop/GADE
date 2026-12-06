//! Deny rules that win in every autonomy mode.
//!
//! A Full-access allow does not override these. A batch that includes one
//! denied path is rejected as a whole by the caller; this module only answers
//! the per-path and per-command question.

use serde_json::Value;

/// Secret and credential paths (FR-SEC-004). `Some` is the human reason.
pub fn denied_secret_path(rel: &str) -> Option<String> {
    let norm = rel.replace('\\', "/");
    let norm = norm.trim().trim_start_matches("./");
    if norm.is_empty() {
        return None;
    }
    let lower = norm.to_ascii_lowercase();
    let name = lower.rsplit('/').next().unwrap_or(&lower);

    if is_dotenv(name) {
        return Some(format!("secret path denied: {norm}"));
    }
    const SUFFIXES: &[&str] = &[".pem", ".p12", ".pfx", ".kdbx"];
    if SUFFIXES.iter().any(|suffix| name.ends_with(suffix)) {
        return Some(format!("secret path denied: {norm}"));
    }
    if is_private_key_name(name) {
        return Some(format!("secret path denied: {norm}"));
    }
    if in_dir(&lower, ".ssh") || in_dir(&lower, ".aws") {
        return Some(format!("secret path denied: {norm}"));
    }
    None
}

/// Destructive git. Benign git (status, diff, commit, fetch) is allowed here;
/// mode policy still applies on top.
pub fn denied_command(command: &str) -> Option<String> {
    for segment in split_commands(command) {
        if let Some(reason) = denied_segment(segment) {
            return Some(reason);
        }
    }
    None
}

/// Tool-level deny checked before the mode allow/ask table.
pub fn denied_tool(name: &str, args: &Value) -> Option<String> {
    match name {
        "exec" => args
            .get("command")
            .and_then(|v| v.as_str())
            .and_then(denied_command),
        "read_file" | "propose_edit" => {
            let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
            if path.is_empty() {
                None
            } else {
                denied_secret_path(path)
            }
        }
        _ => None,
    }
}

fn is_dotenv(name: &str) -> bool {
    if name == ".env" {
        return true;
    }
    if !name.starts_with(".env.") {
        return false;
    }
    !(name.ends_with(".example") || name.ends_with(".sample") || name.ends_with(".template"))
}

fn is_private_key_name(name: &str) -> bool {
    if name.ends_with(".pub") {
        return false;
    }
    const STEMS: &[&str] = &["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"];
    STEMS.iter().any(|stem| {
        name == *stem
            || name.strip_prefix(stem).is_some_and(|rest| {
                rest.is_empty() || rest.starts_with('_') || rest.starts_with('.')
            })
    })
}

fn in_dir(lower: &str, dir: &str) -> bool {
    lower == dir || lower.starts_with(&format!("{dir}/")) || lower.contains(&format!("/{dir}/"))
}

fn split_commands(command: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let bytes = command.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let rest = &command[i..];
        let sep_len = if rest.starts_with("&&") || rest.starts_with("||") {
            2
        } else if rest.starts_with(';') || rest.starts_with('|') || rest.starts_with('\n') {
            1
        } else {
            0
        };
        if sep_len > 0 {
            out.push(command[start..i].trim());
            i += sep_len;
            start = i;
            continue;
        }
        i += 1;
    }
    out.push(command[start..].trim());
    out.retain(|s| !s.is_empty());
    out
}

fn denied_segment(segment: &str) -> Option<String> {
    let words: Vec<&str> = segment.split_whitespace().collect();
    let git_at = words.iter().position(|word| {
        let base = word.rsplit(['/', '\\']).next().unwrap_or(word);
        base.eq_ignore_ascii_case("git") || base.eq_ignore_ascii_case("git.exe")
    })?;
    let mut args = &words[git_at + 1..];
    if args.first().is_some_and(|w| w.eq_ignore_ascii_case("-c")) {
        args = args.get(2..).unwrap_or(&[]);
    }
    if args.first().is_some_and(|w| *w == "-C") {
        args = args.get(2..).unwrap_or(&[]);
    } else if args
        .first()
        .is_some_and(|w| w.starts_with("-C") && *w != "-C")
    {
        args = args.get(1..).unwrap_or(&[]);
    }
    let sub = args.first()?.to_ascii_lowercase();
    let flags: Vec<String> = args
        .iter()
        .skip(1)
        .map(|s| s.to_ascii_lowercase())
        .collect();
    match sub.as_str() {
        "reset" if flags.iter().any(|a| a == "--hard") => {
            Some("destructive git denied: git reset --hard".into())
        }
        "clean" => Some("destructive git denied: git clean".into()),
        "push"
            if flags.iter().any(|a| {
                a == "--force"
                    || a == "-f"
                    || a == "--force-with-lease"
                    || a.starts_with("--force=")
            }) =>
        {
            Some("destructive git denied: force push".into())
        }
        "filter-branch" => Some("destructive git denied: git filter-branch".into()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn secrets_and_templates() {
        assert!(denied_secret_path(".env").is_some());
        assert!(denied_secret_path("app/.env.local").is_some());
        assert!(denied_secret_path(".env.example").is_none());
        assert!(denied_secret_path("certs/server.pem").is_some());
        assert!(denied_secret_path(".ssh/id_ed25519").is_some());
        assert!(denied_secret_path("src/id_list.rs").is_none());
        assert!(denied_secret_path(".aws/credentials").is_some());
        assert!(denied_secret_path("src/main.rs").is_none());
    }

    #[test]
    fn destructive_git_loses_to_no_mode() {
        assert!(denied_command("git reset --hard HEAD").is_some());
        assert!(denied_command("git clean -fd").is_some());
        assert!(denied_command("git push --force origin main").is_some());
        assert!(denied_command("git push -f").is_some());
        assert!(denied_command("echo ok && git reset --hard").is_some());
        assert!(denied_command("git status").is_none());
        assert!(denied_command("git commit -m hello").is_none());
        assert!(denied_command("echo hello").is_none());
        let tool = denied_tool("exec", &json!({ "command": "git clean -xfd" }));
        assert!(tool.is_some());
        assert!(denied_tool("read_file", &json!({ "path": ".env" })).is_some());
        assert!(denied_tool("read_file", &json!({ "path": "src/main.rs" })).is_none());
    }
}
