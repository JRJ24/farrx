//! Minimal Job Object wrapper: the sidecar and every process it starts (Edge included)
//! die together when the job is terminated or closed (S12). Same technique as the
//! system tools' `ProcessTree`, kept local because that one is private to `tools::system`.

use std::ffi::c_void;
use std::mem::size_of;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE};

pub struct Job {
    handle: Option<HANDLE>,
    pid: u32,
}

// A job HANDLE is a kernel object id usable from any thread.
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Job {
    /// Puts the already-spawned process in a kill-on-close job. If that fails, `kill`
    /// falls back to `taskkill /T /F`.
    pub fn adopt(pid: u32) -> Self {
        Self {
            handle: unsafe { Self::make(pid) },
            pid,
        }
    }

    unsafe fn make(pid: u32) -> Option<HANDLE> {
        let job = CreateJobObjectW(None, windows::core::PCWSTR::null()).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let set = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const c_void,
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        let assigned = match OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, pid) {
            Ok(p) => {
                let r = AssignProcessToJobObject(job, p);
                let _ = CloseHandle(p);
                r.is_ok()
            }
            Err(_) => false,
        };
        if set.is_ok() && assigned {
            Some(job)
        } else {
            let _ = CloseHandle(job);
            None
        }
    }

    /// Kills the whole tree now (idempotent).
    pub fn kill(&self) {
        match self.handle {
            Some(job) => unsafe {
                let _ = TerminateJobObject(job, 1);
            },
            None => {
                let _ = std::process::Command::new("taskkill")
                    .args(["/T", "/F", "/PID", &self.pid.to_string()])
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
            }
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // KILL_ON_JOB_CLOSE ends anything still alive.
        if let Some(job) = self.handle.take() {
            unsafe {
                let _ = CloseHandle(job);
            }
        }
    }
}
