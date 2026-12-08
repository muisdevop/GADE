//! Local rewards and invite codes. No network account.

use serde_json::{json, Value};
use std::path::Path;

pub fn points_for(user_turns: usize) -> u64 {
    (user_turns as u64).saturating_mul(10)
}

pub fn invite_code(nonce: u64) -> String {
    format!("gade-{nonce:016x}")
}

pub fn create_invite(root: &Path, nonce: u64) -> Result<Value, String> {
    let path = root.join(".gade").join("invites.json");
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let mut list = read_invites(&path)?;
    let code = invite_code(nonce);
    list.push(json!({ "code": code, "created_at": nonce }));
    let bytes = serde_json::to_vec_pretty(&list).map_err(|e| e.to_string())?;
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(json!({
        "code": code,
        "path": path.to_string_lossy(),
        "count": list.len(),
    }))
}

pub fn list_invites(root: &Path) -> Result<Value, String> {
    let path = root.join(".gade").join("invites.json");
    Ok(json!({ "invites": read_invites(&path)? }))
}

fn read_invites(path: &Path) -> Result<Vec<Value>, String> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_points_are_ten_per_turn() {
        assert_eq!(points_for(0), 0);
        assert_eq!(points_for(3), 30);
    }

    #[test]
    fn unit_invite_code_is_prefixed() {
        assert!(invite_code(1).starts_with("gade-"));
        assert_eq!(invite_code(1).len(), 5 + 16);
    }
}
