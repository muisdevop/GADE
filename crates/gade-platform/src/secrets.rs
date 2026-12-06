//! OS keystore for API keys and other secrets (FR-SEC-001).
//! Values never leave this module as event/log payloads.

const TARGET_PREFIX: &str = "gade/secret/";

#[derive(Debug, Clone)]
pub struct SecretMeta {
    pub name: String,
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

pub use win::{delete, get, list_names, set};
