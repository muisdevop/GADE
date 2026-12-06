//! User-only named pipe (FR-SEC-040). One client; a second connection is refused.

use std::io;
use std::path::Path;

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use std::sync::atomic::{AtomicBool, Ordering};
    use windows_sys::Win32::Foundation::{
        CloseHandle, LocalFree, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_NO_DATA,
        ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, FALSE, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
        TOKEN_USER,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_OVERLAPPED,
        OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
        PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    use windows_sys::Win32::System::Threading::{
        CreateEventW, GetCurrentProcess, OpenProcessToken, WaitForSingleObject, INFINITE,
    };
    use windows_sys::Win32::System::IO::{GetOverlappedResult, OVERLAPPED};

    fn wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    /// SDDL that grants GENERIC_ALL only to the current user.
    fn current_user_sddl() -> io::Result<String> {
        unsafe {
            let mut token: HANDLE = ptr::null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut needed = 0u32;
            GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &mut needed);
            let mut buf = vec![0u8; needed as usize];
            if GetTokenInformation(
                token,
                TokenUser,
                buf.as_mut_ptr() as *mut _,
                needed,
                &mut needed,
            ) == 0
            {
                CloseHandle(token);
                return Err(io::Error::last_os_error());
            }
            CloseHandle(token);
            let user = &*(buf.as_ptr() as *const TOKEN_USER);
            let mut sid_str: *mut u16 = ptr::null_mut();
            if ConvertSidToStringSidW(user.User.Sid, &mut sid_str) == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut len = 0usize;
            while *sid_str.add(len) != 0 {
                len += 1;
            }
            let sid_os = String::from_utf16_lossy(std::slice::from_raw_parts(sid_str, len));
            LocalFree(sid_str as *mut _);
            Ok(format!("D:(A;;GA;;;{sid_os})"))
        }
    }

    struct SecurityBundle {
        attrs: SECURITY_ATTRIBUTES,
        _sd: PSECURITY_DESCRIPTOR,
    }

    impl Drop for SecurityBundle {
        fn drop(&mut self) {
            unsafe {
                if !self._sd.is_null() {
                    LocalFree(self._sd as *mut _);
                }
            }
        }
    }

    fn security_attrs() -> io::Result<SecurityBundle> {
        let sddl = current_user_sddl()?;
        let sddl_w = wide(&sddl);
        unsafe {
            let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl_w.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                ptr::null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let attrs = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd,
                bInheritHandle: FALSE,
            };
            Ok(SecurityBundle { attrs, _sd: sd })
        }
    }

    pub struct PipeListener {
        name: String,
        handle: HANDLE,
        connected: AtomicBool,
        _sec: SecurityBundle,
    }

    unsafe impl Send for PipeListener {}
    unsafe impl Sync for PipeListener {}

    impl PipeListener {
        pub fn bind(name: &str) -> io::Result<Self> {
            let pipe_name = if name.starts_with(r"\\.\pipe\") {
                name.to_string()
            } else {
                format!(r"\\.\pipe\{name}")
            };
            let sec = security_attrs()?;
            let wide_name = wide(&pipe_name);
            // nMaxInstances = 1 so a second client gets ERROR_PIPE_BUSY.
            let handle = unsafe {
                CreateNamedPipeW(
                    wide_name.as_ptr(),
                    PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                    1,
                    64 * 1024,
                    64 * 1024,
                    0,
                    &sec.attrs as *const SECURITY_ATTRIBUTES as *const _,
                )
            };
            if handle == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            Ok(Self {
                name: pipe_name,
                handle,
                connected: AtomicBool::new(false),
                _sec: sec,
            })
        }

        pub fn name(&self) -> &str {
            &self.name
        }

        pub fn accept(&self) -> io::Result<PipeStream> {
            if self.connected.load(Ordering::SeqCst) {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionRefused,
                    "named pipe already has a client",
                ));
            }
            overlapped_connect(self.handle)?;
            self.connected.store(true, Ordering::SeqCst);
            Ok(PipeStream {
                handle: self.handle,
                owns: false,
            })
        }
    }

    impl Drop for PipeListener {
        fn drop(&mut self) {
            unsafe {
                if self.connected.load(Ordering::SeqCst) {
                    let _ = DisconnectNamedPipe(self.handle);
                }
                CloseHandle(self.handle);
            }
        }
    }

    pub struct PipeStream {
        handle: HANDLE,
        owns: bool,
    }

    unsafe impl Send for PipeStream {}

    impl PipeStream {
        pub fn connect(name: &str) -> io::Result<Self> {
            let pipe_name = if name.starts_with(r"\\.\pipe\") {
                name.to_string()
            } else {
                format!(r"\\.\pipe\{name}")
            };
            let wide_name = wide(&pipe_name);
            let handle = unsafe {
                CreateFileW(
                    wide_name.as_ptr(),
                    0xC0000000, // GENERIC_READ | GENERIC_WRITE
                    0,
                    ptr::null_mut(),
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OVERLAPPED,
                    ptr::null_mut(),
                )
            };
            if handle == INVALID_HANDLE_VALUE {
                let err = io::Error::last_os_error();
                if err.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) {
                    return Err(io::Error::new(
                        io::ErrorKind::ConnectionRefused,
                        "pipe already has a client",
                    ));
                }
                return Err(err);
            }
            Ok(Self { handle, owns: true })
        }

        /// Duplicate the underlying handle so a reader and writer can each have
        /// one overlapped operation in flight. A synchronous read on this pipe
        /// blocks the matching write, which is how Save and workspace.open hung.
        pub fn try_clone(&self) -> io::Result<Self> {
            use windows_sys::Win32::Foundation::{DuplicateHandle, DUPLICATE_SAME_ACCESS};
            use windows_sys::Win32::System::Threading::GetCurrentProcess;
            let mut dup: HANDLE = ptr::null_mut();
            let ok = unsafe {
                DuplicateHandle(
                    GetCurrentProcess(),
                    self.handle,
                    GetCurrentProcess(),
                    &mut dup,
                    0,
                    FALSE,
                    DUPLICATE_SAME_ACCESS,
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Self {
                handle: dup,
                owns: true,
            })
        }
    }

    struct Event(HANDLE);

    impl Event {
        fn new() -> io::Result<Self> {
            let handle = unsafe { CreateEventW(ptr::null(), FALSE, FALSE, ptr::null()) };
            if handle.is_null() {
                Err(io::Error::last_os_error())
            } else {
                Ok(Self(handle))
            }
        }
    }

    impl Drop for Event {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    fn overlapped_for(event: &Event) -> OVERLAPPED {
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        overlapped.hEvent = event.0;
        overlapped
    }

    fn pipe_closed(err: &std::io::Error) -> bool {
        matches!(
            err.raw_os_error(),
            Some(code) if code == ERROR_BROKEN_PIPE as i32 || code == ERROR_NO_DATA as i32
        )
    }

    fn finish_io(
        handle: HANDLE,
        ok: i32,
        event: &Event,
        overlapped: &OVERLAPPED,
    ) -> io::Result<usize> {
        if ok == 0 {
            let err = io::Error::last_os_error();
            if pipe_closed(&err) {
                return Ok(0);
            }
            if err.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
                return Err(err);
            }
            let wait = unsafe { WaitForSingleObject(event.0, INFINITE) };
            if wait != WAIT_OBJECT_0 {
                return Err(io::Error::other(format!("pipe wait failed ({wait})")));
            }
        }
        let mut transferred = 0u32;
        let got = unsafe { GetOverlappedResult(handle, overlapped, &mut transferred, FALSE) };
        if got == 0 {
            let err = io::Error::last_os_error();
            if pipe_closed(&err) {
                return Ok(0);
            }
            return Err(err);
        }
        Ok(transferred as usize)
    }

    fn overlapped_connect(handle: HANDLE) -> io::Result<()> {
        let event = Event::new()?;
        let mut overlapped = overlapped_for(&event);
        let ok = unsafe { ConnectNamedPipe(handle, &mut overlapped) };
        if ok != 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32) {
            return Ok(());
        }
        if err.raw_os_error() != Some(ERROR_IO_PENDING as i32) {
            return Err(err);
        }
        let wait = unsafe { WaitForSingleObject(event.0, INFINITE) };
        if wait != WAIT_OBJECT_0 {
            return Err(io::Error::other(format!(
                "pipe connect wait failed ({wait})"
            )));
        }
        let mut transferred = 0u32;
        let got = unsafe { GetOverlappedResult(handle, &overlapped, &mut transferred, FALSE) };
        if got == 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_PIPE_CONNECTED as i32) {
                return Ok(());
            }
            return Err(err);
        }
        Ok(())
    }

    impl io::Read for PipeStream {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if buf.is_empty() {
                return Ok(0);
            }
            let event = Event::new()?;
            let mut overlapped = overlapped_for(&event);
            let ok = unsafe {
                ReadFile(
                    self.handle,
                    buf.as_mut_ptr(),
                    buf.len() as u32,
                    ptr::null_mut(),
                    &mut overlapped,
                )
            };
            finish_io(self.handle, ok, &event, &overlapped)
        }
    }

    impl io::Write for PipeStream {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if buf.is_empty() {
                return Ok(0);
            }
            let event = Event::new()?;
            let mut overlapped = overlapped_for(&event);
            let ok = unsafe {
                WriteFile(
                    self.handle,
                    buf.as_ptr(),
                    buf.len() as u32,
                    ptr::null_mut(),
                    &mut overlapped,
                )
            };
            finish_io(self.handle, ok, &event, &overlapped)
        }

        fn flush(&mut self) -> io::Result<()> {
            // Overlapped WriteFile has already finished (or failed) before write()
            // returns. FlushFileBuffers deadlocks a duplex pipe whose other thread
            // is blocked in ReadFile.
            Ok(())
        }
    }

    impl Drop for PipeStream {
        fn drop(&mut self) {
            if self.owns {
                unsafe {
                    CloseHandle(self.handle);
                }
            }
        }
    }
}

#[cfg(windows)]
pub use win::{PipeListener, PipeStream};

#[cfg(not(windows))]
mod unix_stub {
    use super::*;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::sync::atomic::{AtomicBool, Ordering};

    pub struct PipeListener {
        inner: UnixListener,
        path: std::path::PathBuf,
        taken: AtomicBool,
    }

    impl PipeListener {
        pub fn bind(name: &str) -> io::Result<Self> {
            let path = std::env::temp_dir().join(format!("gade-pipe-{name}"));
            let _ = std::fs::remove_file(&path);
            Ok(Self {
                inner: UnixListener::bind(&path)?,
                path,
                taken: AtomicBool::new(false),
            })
        }

        pub fn name(&self) -> &str {
            self.path.to_str().unwrap_or("")
        }

        pub fn accept(&self) -> io::Result<PipeStream> {
            if self.taken.swap(true, Ordering::SeqCst) {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionRefused,
                    "named pipe already has a client",
                ));
            }
            let (stream, _) = self.inner.accept()?;
            Ok(PipeStream { inner: stream })
        }
    }

    impl Drop for PipeListener {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    pub struct PipeStream {
        inner: UnixStream,
    }

    impl PipeStream {
        pub fn connect(name: &str) -> io::Result<Self> {
            let path = std::env::temp_dir().join(format!("gade-pipe-{name}"));
            Ok(Self {
                inner: UnixStream::connect(path)?,
            })
        }

        pub fn try_clone(&self) -> io::Result<Self> {
            Ok(Self {
                inner: self.inner.try_clone()?,
            })
        }
    }

    impl io::Read for PipeStream {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.inner.read(buf)
        }
    }

    impl io::Write for PipeStream {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.inner.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.inner.flush()
        }
    }
}

#[cfg(not(windows))]
pub use unix_stub::{PipeListener, PipeStream};

/// True when `path` is writable by creating and removing a probe file.
pub fn dir_is_writable(path: &Path) -> bool {
    let probe = path.join(format!(".gade-write-probe-{}", std::process::id()));
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(f) => {
            drop(f);
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}
