//! OS keystore for API keys and other secrets (FR-SEC-001).
//! Values never leave this module as event/log payloads.

const TARGET_PREFIX: &str = "gade/secret/";

#[derive(Debug, Clone)]
pub struct SecretMeta {
    pub name: String,
}

/// Shown when a stored or pasted value is fault text rather than an API token.
pub const BAD_API_KEY_MESSAGE: &str =
    "This text is an error message from a previous failed save. Paste the real Qwen Token Plan key and click Save Qwen.";

/// Empty is a separate fault. This is true for status lines, IPC errors, and any value
/// that cannot be a single HTTP header token.
pub fn looks_like_error_secret(value: &str) -> bool {
    let value = value.trim();
    if value.is_empty() {
        return false;
    }
    let upper = value.to_ascii_uppercase();
    const MARKERS: &[&str] = &[
        "NO_IPC",
        "TAURI IPC",
        "PROVIDER:",
        "INVALID HEADER",
        "BAD HEADER",
        "PROVIDER HTTP ERROR",
        "CORE CALL FAILED",
        "IS NOT AVAILABLE",
    ];
    if MARKERS.iter().any(|marker| upper.contains(marker)) {
        return true;
    }
    const PREFIXES: &[&str] = &[
        "SECRETS:",
        "SECRETS/",
        "BAD_KEY:",
        "NO_SECRET:",
        "NO_PROVIDER:",
        "BAD_PARAMS:",
        "BAD_RESPONSE:",
        "UNKNOWN:",
    ];
    if PREFIXES.iter().any(|prefix| upper.starts_with(prefix)) {
        return true;
    }
    // API tokens are one visible-ASCII word. Fault text has spaces, newlines, or
    // characters such as the em dash in the NO_IPC message, which ureq rejects as a header.
    !value.chars().all(|c| c.is_ascii_graphic())
}

pub fn validate_secret_value(value: &str) -> Result<(), String> {
    let value = value.trim();
    if value.is_empty() {
        return Err("secret value is empty".into());
    }
    if looks_like_error_secret(value) {
        return Err(BAD_API_KEY_MESSAGE.into());
    }
    Ok(())
}

/// Short label for a stored fault. Safe to show in status; the secret value is not included.
pub fn key_fault(value: &str) -> Option<&'static str> {
    if !looks_like_error_secret(value) {
        return None;
    }
    let upper = value.to_ascii_uppercase();
    if upper.contains("NO_IPC") {
        return Some("NO_IPC");
    }
    if upper.contains("TAURI IPC") {
        return Some("Tauri IPC");
    }
    Some("error text")
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::FALSE;
    use windows_sys::Win32::Security::Credentials::{
        CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_ENTERPRISE,
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
    };

    // ERROR_NOT_FOUND = 1168
    const ERROR_NOT_FOUND: i32 = 1168;

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn target(name: &str) -> String {
        format!("{TARGET_PREFIX}{name}")
    }

    fn write_generic(target_w: &[u16], user_w: &mut [u16], blob: &mut [u8], persist: u32) -> bool {
        let cred = CREDENTIALW {
            Flags: 0,
            Type: CRED_TYPE_GENERIC,
            TargetName: target_w.as_ptr() as *mut u16,
            Comment: std::ptr::null_mut(),
            LastWritten: unsafe { std::mem::zeroed() },
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: persist,
            AttributeCount: 0,
            Attributes: std::ptr::null_mut(),
            TargetAlias: std::ptr::null_mut(),
            UserName: user_w.as_mut_ptr(),
        };
        unsafe { CredWriteW(&cred, 0) != FALSE }
    }

    pub fn set(name: &str, value: &str) -> Result<(), String> {
        if name.is_empty() || name.contains('/') || name.contains('\\') {
            return Err("invalid secret name".into());
        }
        if value.is_empty() {
            return Err("secret value is empty".into());
        }
        // CredWriteW replaces a credential with the same target and type, so a later
        // Save with a real key overwrites whatever was stored under this name.
        let target_w = wide(&target(name));
        let mut blob: Vec<u8> = value.as_bytes().to_vec();
        // A null UserName is ERROR_INVALID_PARAMETER on some Windows builds.
        let mut user_w = wide("gade");
        let local_ok = write_generic(
            &target_w,
            &mut user_w,
            &mut blob,
            CRED_PERSIST_LOCAL_MACHINE,
        );
        if local_ok {
            blob.fill(0);
            return Ok(());
        }
        let local_err = std::io::Error::last_os_error();
        let enterprise_ok =
            write_generic(&target_w, &mut user_w, &mut blob, CRED_PERSIST_ENTERPRISE);
        blob.fill(0);
        if enterprise_ok {
            return Ok(());
        }
        let enterprise_err = std::io::Error::last_os_error();
        Err(format!(
            "CredWriteW failed: {local_err}; enterprise retry: {enterprise_err}"
        ))
    }

    pub fn get(name: &str) -> Result<Option<String>, String> {
        let target_w = wide(&target(name));
        let mut ptr = std::ptr::null_mut();
        let ok = unsafe { CredReadW(target_w.as_ptr(), CRED_TYPE_GENERIC, 0, &mut ptr) };
        if ok == FALSE {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_NOT_FOUND) {
                return Ok(None);
            }
            return Err(format!("CredReadW failed: {err}"));
        }
        let value = unsafe {
            let cred = &*ptr;
            let slice =
                std::slice::from_raw_parts(cred.CredentialBlob, cred.CredentialBlobSize as usize);
            String::from_utf8_lossy(slice).into_owned()
        };
        unsafe { CredFree(ptr as *const _) };
        Ok(Some(value))
    }

    pub fn delete(name: &str) -> Result<bool, String> {
        let target_w = wide(&target(name));
        let ok = unsafe { CredDeleteW(target_w.as_ptr(), CRED_TYPE_GENERIC, 0) };
        if ok == FALSE {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_NOT_FOUND) {
                return Ok(false);
            }
            return Err(format!("CredDeleteW failed: {err}"));
        }
        Ok(true)
    }

    pub fn list_names(index: &[String]) -> Vec<SecretMeta> {
        index
            .iter()
            .filter(|n| get(n).ok().flatten().is_some())
            .map(|n| SecretMeta { name: n.clone() })
            .collect()
    }
}

#[cfg(not(windows))]
mod win {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn vault_dir() -> PathBuf {
        crate::paths::data_dir().join("secrets")
    }

    pub fn set(name: &str, value: &str) -> Result<(), String> {
        if name.is_empty() || name.contains('/') || name.contains('\\') {
            return Err("invalid secret name".into());
        }
        if value.is_empty() {
            return Err("secret value is empty".into());
        }
        // write() replaces the file, so a later Save overwrites the stored secret.
        let dir = vault_dir();
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        fs::write(dir.join(name), value.as_bytes()).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get(name: &str) -> Result<Option<String>, String> {
        let path = vault_dir().join(name);
        match fs::read_to_string(path) {
            Ok(s) => Ok(Some(s)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn delete(name: &str) -> Result<bool, String> {
        let path = vault_dir().join(name);
        match fs::remove_file(path) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn list_names(index: &[String]) -> Vec<SecretMeta> {
        index
            .iter()
            .filter(|n| get(n).ok().flatten().is_some())
            .map(|n| SecretMeta { name: n.clone() })
            .collect()
    }
}

pub use win::{delete, get, list_names};

/// Store `value` under `name`, replacing any secret already stored under that name.
///
/// Empty values and status/error text are refused so a fault string cannot become an API key.
pub fn set(name: &str, value: &str) -> Result<(), String> {
    let value = value.trim();
    validate_secret_value(value)?;
    win::set(name, value)
}

/// Plant a secret exactly as given, skipping the fault-text check.
/// Core tests use this to simulate a key stored before validation existed.
#[cfg(feature = "test-utils")]
#[doc(hidden)]
pub fn set_raw_for_test(name: &str, value: &str) -> Result<(), String> {
    win::set(name, value)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct SecretCleanup(String);

    impl Drop for SecretCleanup {
        fn drop(&mut self) {
            let _ = delete(&self.0);
        }
    }

    #[test]
    fn rejects_empty_and_fault_text() {
        assert!(validate_secret_value("").is_err());
        assert!(validate_secret_value("   ").is_err());
        assert!(validate_secret_value("sk-test-not-a-real-key").is_ok());
        assert!(!looks_like_error_secret(""));
        assert!(!looks_like_error_secret("sk-test-not-a-real-key"));
        assert_eq!(key_fault("sk-test-not-a-real-key"), None);
        assert_eq!(
            key_fault("NO_IPC: Tauri IPC is not available"),
            Some("NO_IPC")
        );
        assert_eq!(key_fault("not a token"), Some("error text"));

        let samples = [
            "NO_IPC",
            "NO_IPC: Tauri IPC is not available in this page — opening the Vite URL has no invoke bridge.",
            "PROVIDER: provider HTTP error: Bad Header: invalid header 'authorization: Bearer NO_IPC: Tauri IPC is not available...'",
            "SECRETS: secret value is empty",
            "BAD_KEY: saved fault",
            "This text has spaces",
        ];
        for sample in samples {
            assert!(
                looks_like_error_secret(sample),
                "expected fault text: {sample}"
            );
            assert!(validate_secret_value(sample).is_err(), "{sample}");
        }
    }

    #[test]
    fn set_replaces_previous_value_and_keeps_it_when_refusing_fault_text() {
        let name = format!(
            "gade-overwrite-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        );
        let _cleanup = SecretCleanup(name.clone());
        set(&name, "sk-first-key").unwrap();
        assert_eq!(get(&name).unwrap().as_deref(), Some("sk-first-key"));
        set(&name, "  sk-second-key  ").unwrap();
        assert_eq!(get(&name).unwrap().as_deref(), Some("sk-second-key"));
        let refused = set(&name, "NO_IPC: Tauri IPC is not available").unwrap_err();
        assert!(refused.contains("Save Qwen"), "{refused}");
        assert_eq!(get(&name).unwrap().as_deref(), Some("sk-second-key"));
    }
}
