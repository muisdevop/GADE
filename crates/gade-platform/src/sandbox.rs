//! Best-effort constrained execution (R0.3 foundation).
//!
//! This is not an AppContainer. On Windows the launcher tries, in order:
//! a restricted token (privileges dropped, Administrators deny-only, medium
//! integrity), a Job Object (kill on close, UI restrictions, bandwidth cap),
//! and a workspace-local profile redirect (`.gade/sandbox` for
//! `USERPROFILE` / `TEMP` / `APPDATA`). Writes outside the workspace are not
//! an OS boundary: known-folder APIs still see the real profile, and a
//! command with an absolute path can still touch it. See `docs/r03-sandbox.md`.

use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::job::{Job, JobLimits};

const OUTPUT_CEILING: usize = 256 * 1024;

/// Shown by `exec.tier` and the desktop window.
pub const STATUS: &str = "Direct is the default. Sandboxed is a best-effort Windows constraint (restricted token, job kill/UI/bandwidth, profile env redirected into .gade/sandbox). It is not AppContainer: writes outside the workspace are not OS-enforced.";

/// `exec.tier` status word. `partial` means the launcher runs, with gaps.
pub const STATUS_CODE: &str = "partial";

pub fn available() -> bool {
    true
}

/// What a sandboxed launch will attempt. Not a measurement of one process.
pub fn capability() -> Value {
    json!({
        "appcontainer": false,
        "status": STATUS_CODE,
        "job_kill_on_close": true,
        "ui_restrictions": "best_effort",
        "network": "job_bandwidth_cap_best_effort",
        "restricted_token": "best_effort",
        "integrity": "medium_when_restricted_token_applies",
        "cwd": "workspace",
        "profile_env_redirect": ".gade/sandbox",
        "writes_outside_workspace": "not_os_enforced",
        "known_folder_apis": "not_blocked",
    })
}

pub fn run(
    cwd: &Path,
    command: &str,
    timeout_secs: u64,
    cancel: Option<&AtomicBool>,
) -> Result<Value, String> {
    if command.contains('\0') {
        return Err("command contains NUL".into());
    }
    let home = prepare_home(cwd)?;
    let env = sandbox_env(&home);
    let job = Job::create().ok();
    let limits = job.as_ref().map(Job::tighten).unwrap_or_else(JobLimits::none);
    #[cfg(windows)]
    if let Some(job) = job.as_ref() {
        match win::try_restricted(cwd, command, &env, job, &limits, timeout_secs, cancel) {
            Ok(Some(value)) => return Ok(value),
            Ok(None) => {}
            Err(err) => return Err(err),
        }
    }
    command_run(cwd, command, &env, job.as_ref(), &limits, timeout_secs, cancel)
}

fn prepare_home(cwd: &Path) -> Result<PathBuf, String> {
    let gade = cwd.join(".gade");
    let home = gade.join("sandbox");
    std::fs::create_dir_all(home.join("Temp")).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(home.join("AppData").join("Roaming")).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(home.join("AppData").join("Local")).map_err(|e| e.to_string())?;
    let ignore = gade.join(".gitignore");
    let mut text = std::fs::read_to_string(&ignore).unwrap_or_default();
    for line in ["sandbox/", "worktrees/"] {
        if !text.lines().any(|existing| existing.trim() == line) {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(line);
            text.push('\n');
        }
    }
    let _ = std::fs::write(ignore, text);
    Ok(home)
}

fn sandbox_env(home: &Path) -> Vec<(String, String)> {
    let mut env = Vec::new();
    for key in [
        "PATH",
        "PATHEXT",
        "SystemRoot",
        "SYSTEMROOT",
        "COMSPEC",
        "WINDIR",
        "LANG",
        "LC_ALL",
        "NUMBER_OF_PROCESSORS",
        "PROCESSOR_ARCHITECTURE",
        "OS",
    ] {
        if let Ok(value) = std::env::var(key) {
            env.push((key.to_string(), value));
        }
    }
    let home_s = home.to_string_lossy().to_string();
    let temp = home.join("Temp").to_string_lossy().to_string();
    let roaming = home.join("AppData").join("Roaming").to_string_lossy().to_string();
    let local = home.join("AppData").join("Local").to_string_lossy().to_string();
    env.push(("HOME".into(), home_s.clone()));
    env.push(("USERPROFILE".into(), home_s.clone()));
    env.push(("TEMP".into(), temp.clone()));
    env.push(("TMP".into(), temp));
    env.push(("TMPDIR".into(), home_s.clone()));
    env.push(("APPDATA".into(), roaming));
    env.push(("LOCALAPPDATA".into(), local));
    #[cfg(windows)]
    {
        let displayed = home_s.replace('/', "\\");
        if displayed.len() >= 2 && displayed.as_bytes()[1] == b':' {
            env.push(("HOMEDRIVE".into(), displayed[..2].to_string()));
            env.push(("HOMEPATH".into(), displayed[2..].to_string()));
        }
    }
    env.push(("GADE_SANDBOX".into(), "1".into()));
    env
}

fn constraints(limits: &JobLimits, in_job: bool, token: &str, integrity: &str) -> Value {
    json!({
        "appcontainer": false,
        "job_kill_on_close": in_job,
        "ui_restricted": limits.ui_restricted && in_job,
        "network_blocked": limits.network_blocked && in_job,
        "restricted_token": token == "restricted",
        "token": token,
        "integrity": integrity,
        "cwd": "workspace",
        "profile_env_redirect": ".gade/sandbox",
        "writes_outside_workspace": "not_os_enforced",
        "known_folder_apis": "not_blocked",
    })
}

#[allow(clippy::too_many_arguments)]
fn finish(
    exit_code: Option<i32>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    timed_out: bool,
    cancelled: bool,
    tree_kill: bool,
    started: Instant,
    limits: &JobLimits,
    token: &str,
    integrity: &str,
) -> Value {
    let (stdout, stdout_truncated) = clip(stdout);
    let (stderr, stderr_truncated) = clip(stderr);
    json!({
        "exit_code": exit_code,
        "stdout": stdout,
        "stderr": stderr,
        "stdout_truncated": stdout_truncated,
        "stderr_truncated": stderr_truncated,
        "timed_out": timed_out,
        "cancelled": cancelled,
        "tier": "sandboxed",
        "tree_kill": tree_kill,
        "pty": false,
        "duration_ms": started.elapsed().as_millis(),
        "constraints": constraints(limits, tree_kill, token, integrity),
    })
}

fn clip(mut bytes: Vec<u8>) -> (String, bool) {
    let truncated = bytes.len() > OUTPUT_CEILING;
    if truncated {
        bytes.truncate(OUTPUT_CEILING);
    }
    (String::from_utf8_lossy(&bytes).into_owned(), truncated)
}

fn command_run(
    cwd: &Path,
    command: &str,
    env: &[(String, String)],
    job: Option<&Job>,
    limits: &JobLimits,
    timeout_secs: u64,
    cancel: Option<&AtomicBool>,
) -> Result<Value, String> {
    let timeout_secs = timeout_secs.clamp(1, 30);
    let mut child = if cfg!(windows) {
        Command::new("cmd")
            .args(["/D", "/C", command])
            .current_dir(cwd)
            .env_clear()
            .envs(env.iter().cloned())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?
    } else {
        Command::new("sh")
            .args(["-c", command])
            .current_dir(cwd)
            .env_clear()
            .envs(env.iter().cloned())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?
    };
    let tree_kill = match job {
        Some(job) => job.assign_pid(child.id()).is_ok(),
        None => false,
    };
    let started = Instant::now();
    let timeout = Duration::from_secs(timeout_secs);
    loop {
        if cancel.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(finish(
                None,
                Vec::new(),
                b"killed: agent paused/cancelled".to_vec(),
                false,
                true,
                tree_kill,
                started,
                limits,
                "inherited",
                "unchanged",
            ));
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut stdout = Vec::new();
                let mut stderr = Vec::new();
                if let Some(mut out) = child.stdout.take() {
                    let _ = out.read_to_end(&mut stdout);
                }
                if let Some(mut err) = child.stderr.take() {
                    let _ = err.read_to_end(&mut stderr);
                }
                return Ok(finish(
                    status.code(),
                    stdout,
                    stderr,
                    false,
                    false,
                    tree_kill,
                    started,
                    limits,
                    "inherited",
                    "unchanged",
                ));
            }
            Ok(None) => {
                if started.elapsed() > timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Ok(finish(
                        None,
                        Vec::new(),
                        b"killed: exceeded timeout".to_vec(),
                        true,
                        false,
                        tree_kill,
                        started,
                        limits,
                        "inherited",
                        "unchanged",
                    ));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(err) => return Err(err.to_string()),
        }
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::fs::File;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::Foundation::{
        CloseHandle, SetHandleInformation, HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE,
        WAIT_OBJECT_0,
    };
    use windows_sys::Win32::Security::{
        CreateRestrictedToken, CreateWellKnownSid, DuplicateTokenEx, SetTokenInformation,
        DISABLE_MAX_PRIVILEGE, LUA_TOKEN, SANDBOX_INERT,
        SECURITY_ATTRIBUTES, SECURITY_MAX_SID_SIZE, SID_AND_ATTRIBUTES, TOKEN_ADJUST_DEFAULT,
        TOKEN_ALL_ACCESS, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_MANDATORY_LABEL,
        TOKEN_QUERY, TokenIntegrityLevel, TokenPrimary, WinBuiltinAdministratorsSid,
        WinMediumLabelSid, SecurityImpersonation,
    };
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{
        CreateProcessAsUserW, CreateProcessWithTokenW, GetCurrentProcess, GetExitCodeProcess,
        OpenProcessToken,
        ResumeThread, TerminateProcess, WaitForSingleObject, CREATE_NO_WINDOW, CREATE_SUSPENDED,
        CREATE_UNICODE_ENVIRONMENT, PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW,
    };

    const SE_GROUP_INTEGRITY: u32 = 0x20;
    const SE_GROUP_USE_FOR_DENY_ONLY: u32 = 0x10;

    struct Raw(HANDLE);

    impl Raw {
        fn new(handle: HANDLE) -> Self {
            Self(handle)
        }

        fn get(&self) -> HANDLE {
            self.0
        }

        fn take(&mut self) -> HANDLE {
            let handle = self.0;
            self.0 = std::ptr::null_mut();
            handle
        }
    }

    impl Drop for Raw {
        fn drop(&mut self) {
            if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    /// `Ok(None)` means the process was not started and the caller should use `cmd`.
    /// `Err` means a process was started and then failed; do not start a second one.
    pub fn try_restricted(
        cwd: &Path,
        command: &str,
        env: &[(String, String)],
        job: &Job,
        limits: &JobLimits,
        timeout_secs: u64,
        cancel: Option<&AtomicBool>,
    ) -> Result<Option<Value>, String> {
        let Some((handle, integrity)) = restricted_token() else {
            return Ok(None);
        };
        let token = Raw::new(handle);
        let cmd = cmd_exe();
        if !cmd.exists() {
            return Ok(None);
        }
        let mut cmdline = wide(&format!("cmd.exe /D /C {command}"));
        let app = wide_os(cmd.as_os_str());
        let dir = wide_os(cwd.as_os_str());
        let env_block = wide_env(env);
        let (stdout_read, stdout_write) = match pipe(true) {
            Ok(pair) => pair,
            Err(_) => return Ok(None),
        };
        let (stderr_read, stderr_write) = match pipe(true) {
            Ok(pair) => pair,
            Err(_) => return Ok(None),
        };
        let (stdin_read, stdin_write) = match pipe(false) {
            Ok(pair) => pair,
            Err(_) => return Ok(None),
        };
        drop(stdin_write);
        let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        si.dwFlags = STARTF_USESTDHANDLES;
        si.hStdInput = stdin_read.get();
        si.hStdOutput = stdout_write.get();
        si.hStdError = stderr_write.get();
        let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
        let flags = CREATE_NO_WINDOW | CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT;
        let mut ok = unsafe {
            CreateProcessAsUserW(
                token.get(),
                app.as_ptr(),
                cmdline.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
                flags,
                env_block.as_ptr() as *const _,
                dir.as_ptr(),
                &si,
                &mut pi,
            )
        };
        // CreateProcessAsUserW needs SeAssignPrimaryTokenPrivilege, which a normal
        // interactive token does not have. CreateProcessWithTokenW needs only
        // SeImpersonatePrivilege, which interactive sessions usually do have.
        if ok == 0 {
            ok = unsafe {
                CreateProcessWithTokenW(
                    token.get(),
                    0,
                    app.as_ptr(),
                    cmdline.as_mut_ptr(),
                    flags,
                    env_block.as_ptr() as *const _,
                    dir.as_ptr(),
                    &si,
                    &mut pi,
                )
            };
        }
        if ok == 0 {
            return Ok(None);
        }
        let process = Raw::new(pi.hProcess);
        let thread = Raw::new(pi.hThread);
        // Parent must drop the child's write ends or reads never see EOF.
        drop(stdout_write);
        drop(stderr_write);
        drop(stdin_read);
        let tree_kill = assign_handle(job, process.get());
        if unsafe { ResumeThread(thread.get()) } == u32::MAX {
            unsafe { TerminateProcess(process.get(), 1) };
            return Err("ResumeThread failed after sandboxed create".into());
        }
        let started = Instant::now();
        let timeout = Duration::from_secs(timeout_secs.clamp(1, 30));
        let outcome = wait_process(process.get(), started, timeout, cancel);
        let stdout = read_handle(stdout_read);
        let stderr = read_handle(stderr_read);
        drop(thread);
        drop(process);
        drop(token);
        match outcome {
            WaitEnd::Exited(code) => Ok(Some(finish(
                Some(code as i32),
                stdout,
                stderr,
                false,
                false,
                tree_kill,
                started,
                limits,
                "restricted",
                integrity,
            ))),
            WaitEnd::TimedOut => Ok(Some(finish(
                None,
                stdout,
                b"killed: exceeded timeout".to_vec(),
                true,
                false,
                tree_kill,
                started,
                limits,
                "restricted",
                integrity,
            ))),
            WaitEnd::Cancelled => Ok(Some(finish(
                None,
                stdout,
                b"killed: agent paused/cancelled".to_vec(),
                false,
                true,
                tree_kill,
                started,
                limits,
                "restricted",
                integrity,
            ))),
        }
    }

    enum WaitEnd {
        Exited(u32),
        TimedOut,
        Cancelled,
    }

    fn wait_process(
        process: HANDLE,
        started: Instant,
        timeout: Duration,
        cancel: Option<&AtomicBool>,
    ) -> WaitEnd {
        loop {
            if cancel.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
                unsafe { TerminateProcess(process, 1) };
                let _ = unsafe { WaitForSingleObject(process, 1000) };
                return WaitEnd::Cancelled;
            }
            let waited = unsafe { WaitForSingleObject(process, 50) };
            if waited == WAIT_OBJECT_0 {
                let mut code = 0u32;
                unsafe { GetExitCodeProcess(process, &mut code) };
                return WaitEnd::Exited(code);
            }
            if started.elapsed() > timeout {
                unsafe { TerminateProcess(process, 1) };
                let _ = unsafe { WaitForSingleObject(process, 1000) };
                return WaitEnd::TimedOut;
            }
        }
    }

    fn assign_handle(job: &Job, process: HANDLE) -> bool {
        // AssignProcessToJobObject needs a process id. Open via the pid if present.
        let pid = unsafe { windows_sys::Win32::System::Threading::GetProcessId(process) };
        if pid == 0 {
            return false;
        }
        job.assign_pid(pid).is_ok()
    }

    fn read_handle(mut owned: Raw) -> Vec<u8> {
        let handle = owned.take();
        if handle.is_null() || handle == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let mut file = unsafe { File::from_raw_handle(handle) };
        let mut buf = Vec::new();
        let _ = file.read_to_end(&mut buf);
        buf
    }

    /// `child_writes` is stdout/stderr. Otherwise the child reads (stdin).
    fn pipe(child_writes: bool) -> Result<(Raw, Raw), String> {
        let mut sa: SECURITY_ATTRIBUTES = unsafe { std::mem::zeroed() };
        sa.nLength = std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32;
        sa.bInheritHandle = 1;
        let mut read = std::ptr::null_mut();
        let mut write = std::ptr::null_mut();
        let ok = unsafe { CreatePipe(&mut read, &mut write, &sa, 0) };
        if ok == 0 {
            return Err("CreatePipe failed".into());
        }
        let parent_end = if child_writes { read } else { write };
        unsafe {
            SetHandleInformation(parent_end, HANDLE_FLAG_INHERIT, 0);
        }
        Ok((Raw::new(read), Raw::new(write)))
    }

    /// Returns the token and the integrity label that was applied.
    fn restricted_token() -> Option<(HANDLE, &'static str)> {
        let mut current = std::ptr::null_mut();
        let access = TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT;
        let opened = unsafe { OpenProcessToken(GetCurrentProcess(), access, &mut current) };
        if opened == 0 {
            return None;
        }
        let current = Raw::new(current);
        let mut primary = std::ptr::null_mut();
        let duplicated = unsafe {
            DuplicateTokenEx(
                current.get(),
                TOKEN_ALL_ACCESS,
                std::ptr::null(),
                SecurityImpersonation,
                TokenPrimary,
                &mut primary,
            )
        };
        if duplicated == 0 {
            return None;
        }
        let primary = Raw::new(primary);
        let admin = well_known(WinBuiltinAdministratorsSid);
        let mut restricted = std::ptr::null_mut();
        let created = if let Some(admin) = admin.as_ref() {
            let disable = SID_AND_ATTRIBUTES {
                Sid: admin.as_ptr() as *mut _,
                Attributes: SE_GROUP_USE_FOR_DENY_ONLY,
            };
            unsafe {
                CreateRestrictedToken(
                    primary.get(),
                    DISABLE_MAX_PRIVILEGE | SANDBOX_INERT | LUA_TOKEN,
                    1,
                    &disable,
                    0,
                    std::ptr::null(),
                    0,
                    std::ptr::null(),
                    &mut restricted,
                )
            }
        } else {
            0
        };
        if created == 0 {
            let again = unsafe {
                CreateRestrictedToken(
                    primary.get(),
                    DISABLE_MAX_PRIVILEGE | SANDBOX_INERT | LUA_TOKEN,
                    0,
                    std::ptr::null(),
                    0,
                    std::ptr::null(),
                    0,
                    std::ptr::null(),
                    &mut restricted,
                )
            };
            if again == 0 {
                return None;
            }
        }
        let integrity = if set_medium_integrity(restricted) {
            "medium"
        } else {
            "unchanged"
        };
        Some((restricted, integrity))
    }

    fn set_medium_integrity(token: HANDLE) -> bool {
        let Some(mut sid) = well_known(WinMediumLabelSid) else {
            return false;
        };
        let mut label = TOKEN_MANDATORY_LABEL {
            Label: SID_AND_ATTRIBUTES {
                Sid: sid.as_mut_ptr() as *mut _,
                Attributes: SE_GROUP_INTEGRITY,
            },
        };
        let size = std::mem::size_of::<TOKEN_MANDATORY_LABEL>() + sid.len();
        let ok = unsafe {
            SetTokenInformation(
                token,
                TokenIntegrityLevel,
                &mut label as *mut _ as *const _,
                size as u32,
            )
        };
        ok != 0
    }

    fn well_known(kind: i32) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; SECURITY_MAX_SID_SIZE as usize];
        let mut len = SECURITY_MAX_SID_SIZE;
        let ok = unsafe {
            CreateWellKnownSid(
                kind,
                std::ptr::null_mut(),
                buf.as_mut_ptr() as *mut _,
                &mut len,
            )
        };
        if ok == 0 {
            return None;
        }
        buf.truncate(len as usize);
        Some(buf)
    }

    fn cmd_exe() -> PathBuf {
        if let Ok(comspec) = std::env::var("ComSpec") {
            let path = PathBuf::from(comspec);
            if path.is_file() {
                return path;
            }
        }
        PathBuf::from(r"C:\Windows\System32\cmd.exe")
    }

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn wide_os(text: &std::ffi::OsStr) -> Vec<u16> {
        text.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn wide_env(pairs: &[(String, String)]) -> Vec<u16> {
        let mut block = Vec::new();
        for (key, value) in pairs {
            if key.is_empty() || key.contains('=') || key.contains('\0') || value.contains('\0') {
                continue;
            }
            block.extend(format!("{key}={value}").encode_utf16());
            block.push(0);
        }
        block.push(0);
        block
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capability_does_not_claim_appcontainer() {
        assert!(available());
        let caps = capability();
        assert_eq!(caps["appcontainer"], false);
        assert_eq!(caps["writes_outside_workspace"], "not_os_enforced");
        assert_eq!(caps["status"], "partial");
        assert!(STATUS.contains("not AppContainer"));
    }

    #[test]
    fn sandboxed_echo_runs_with_profile_redirect() {
        let dir = std::env::temp_dir().join(format!(
            "gade-sandbox-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let out = run(&dir, "echo sandbox-ok", 15, None).unwrap();
        let stdout = out["stdout"].as_str().unwrap().to_lowercase();
        assert!(stdout.contains("sandbox-ok"), "{out}");
        assert_eq!(out["tier"], "sandboxed");
        assert_eq!(out["constraints"]["appcontainer"], false);
        assert_eq!(
            out["constraints"]["writes_outside_workspace"],
            "not_os_enforced"
        );
        let probe = if cfg!(windows) {
            "echo %USERPROFILE%"
        } else {
            "printf '%s' \"$USERPROFILE$HOME\""
        };
        let home = run(&dir, probe, 15, None).unwrap();
        let shown = home["stdout"].as_str().unwrap().replace('/', "\\");
        assert!(
            shown.to_lowercase().contains(".gade") && shown.to_lowercase().contains("sandbox"),
            "{home}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
