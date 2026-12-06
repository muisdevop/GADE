//! Windows Job Objects for process-tree kill (FR-EXEC-005).

#[cfg(windows)]
mod win {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::OpenProcess;
    use windows_sys::Win32::System::Threading::{PROCESS_SET_QUOTA, PROCESS_TERMINATE};

    pub struct Job(HANDLE);

    impl Job {
        pub fn create() -> Result<Self, String> {
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() || handle == INVALID_HANDLE_VALUE {
                return Err(format!(
                    "CreateJobObjectW failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let ok = unsafe {
                SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    &mut info as *mut _ as *mut _,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            };
            if ok == 0 {
                unsafe { CloseHandle(handle) };
                return Err(format!(
                    "SetInformationJobObject failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            Ok(Self(handle))
        }

        pub fn assign_pid(&self, pid: u32) -> Result<(), String> {
            let proc = unsafe { OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid) };
            if proc.is_null() || proc == INVALID_HANDLE_VALUE {
                return Err(format!(
                    "OpenProcess failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let ok = unsafe { AssignProcessToJobObject(self.0, proc) };
            unsafe { CloseHandle(proc) };
            if ok == 0 {
                return Err(format!(
                    "AssignProcessToJobObject failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            Ok(())
        }

        /// Best-effort UI and network limits. Failures are reported, not fatal.
        /// Network uses a job bandwidth cap of 0 bytes/sec, which is not a firewall.
        pub fn tighten(&self) -> super::JobLimits {
            super::JobLimits {
                ui_restricted: ui_restrictions(self.0),
                network_blocked: block_network(self.0),
            }
        }
    }

    fn ui_restrictions(handle: HANDLE) -> bool {
        use windows_sys::Win32::System::JobObjects::{
            JobObjectBasicUIRestrictions, JOBOBJECT_BASIC_UI_RESTRICTIONS,
            JOB_OBJECT_UILIMIT_DESKTOP, JOB_OBJECT_UILIMIT_DISPLAYSETTINGS,
            JOB_OBJECT_UILIMIT_EXITWINDOWS, JOB_OBJECT_UILIMIT_GLOBALATOMS,
            JOB_OBJECT_UILIMIT_READCLIPBOARD, JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS,
            JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
        };
        let mut ui: JOBOBJECT_BASIC_UI_RESTRICTIONS = unsafe { std::mem::zeroed() };
        ui.UIRestrictionsClass = JOB_OBJECT_UILIMIT_READCLIPBOARD
            | JOB_OBJECT_UILIMIT_WRITECLIPBOARD
            | JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS
            | JOB_OBJECT_UILIMIT_DISPLAYSETTINGS
            | JOB_OBJECT_UILIMIT_GLOBALATOMS
            | JOB_OBJECT_UILIMIT_DESKTOP
            | JOB_OBJECT_UILIMIT_EXITWINDOWS;
        let ok = unsafe {
            SetInformationJobObject(
                handle,
                JobObjectBasicUIRestrictions,
                &ui as *const _ as *mut _,
                std::mem::size_of::<JOBOBJECT_BASIC_UI_RESTRICTIONS>() as u32,
            )
        };
        ok != 0
    }

    fn block_network(handle: HANDLE) -> bool {
        use windows_sys::Win32::System::JobObjects::{
            JobObjectNetRateControlInformation, JOBOBJECT_NET_RATE_CONTROL_INFORMATION,
            JOB_OBJECT_NET_RATE_CONTROL_ENABLE, JOB_OBJECT_NET_RATE_CONTROL_MAX_BANDWIDTH,
        };
        for bandwidth in [0u64, 1] {
            let mut net: JOBOBJECT_NET_RATE_CONTROL_INFORMATION = unsafe { std::mem::zeroed() };
            net.MaxBandwidth = bandwidth;
            net.ControlFlags =
                JOB_OBJECT_NET_RATE_CONTROL_ENABLE | JOB_OBJECT_NET_RATE_CONTROL_MAX_BANDWIDTH;
            let ok = unsafe {
                SetInformationJobObject(
                    handle,
                    JobObjectNetRateControlInformation,
                    &net as *const _ as *mut _,
                    std::mem::size_of::<JOBOBJECT_NET_RATE_CONTROL_INFORMATION>() as u32,
                )
            };
            if ok != 0 {
                return true;
            }
        }
        false
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // Closing the job with KILL_ON_JOB_CLOSE terminates the whole tree.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

#[cfg(windows)]
pub use win::Job;

/// Which optional job limits were accepted by the OS.
#[derive(Debug, Clone, Copy)]
pub struct JobLimits {
    pub ui_restricted: bool,
    pub network_blocked: bool,
}

impl JobLimits {
    pub fn none() -> Self {
        Self {
            ui_restricted: false,
            network_blocked: false,
        }
    }
}

#[cfg(not(windows))]
pub struct Job;

#[cfg(not(windows))]
impl Job {
    pub fn create() -> Result<Self, String> {
        Ok(Self)
    }
    pub fn assign_pid(&self, _pid: u32) -> Result<(), String> {
        Ok(())
    }

    pub fn tighten(&self) -> JobLimits {
        JobLimits::none()
    }
}
