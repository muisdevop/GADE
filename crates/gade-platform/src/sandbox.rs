//! Sandboxed execution tier (Windows AppContainer). Not implemented.
//!
//! Direct is the only tier that runs a process. This module is the hook a
//! later R0.3 change will call. It does not pretend a working-directory jail
//! or a Job Object is a sandbox: Job Objects kill a process tree, they do not
//! restrict the filesystem or the network.

/// Shown by `exec.tier` and the desktop window.
pub const STATUS: &str = "Direct is the default execution tier. Sandboxed (Windows AppContainer) is not implemented; it is scheduled for R0.3 and is not simulated.";

/// Returned when a caller asks to run on the Sandboxed tier.
pub const UNAVAILABLE: &str = "Sandboxed tier is not available. AppContainer isolation is not implemented, so this command was not run. Direct remains the default.";

pub fn available() -> bool {
    false
}

/// Future AppContainer launcher. It never starts a process.
pub fn launch_sandboxed(_command: &str, _cwd: &std::path::Path) -> Result<(), String> {
    Err(UNAVAILABLE.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandboxed_launch_does_not_succeed() {
        assert!(!available());
        let err = launch_sandboxed("echo hi", std::path::Path::new(".")).unwrap_err();
        assert!(err.contains("not available"));
        assert!(err.contains("not run"));
    }
}
