//! Thin Win32 layer for the system tools: visible windows, graceful close and
//! process-tree control through a Job Object (S12).

use std::ffi::c_void;
use std::mem::size_of;

use windows::core::{BOOL, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SET_QUOTA, PROCESS_TERMINATE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindow, GetWindowLongW, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsWindowVisible, PostMessageW, GWL_EXSTYLE, GW_OWNER, WM_CLOSE,
    WS_EX_TOOLWINDOW,
};

/// A visible top-level application window.
#[derive(Debug, Clone)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub title: String,
    /// Full path of the owning executable ("" if it cannot be read).
    pub exe_path: String,
}

fn image_path(pid: u32) -> String {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok =
            QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
                .is_ok();
        let _ = CloseHandle(h);
        if ok {
            String::from_utf16_lossy(&buf[..len as usize])
        } else {
            String::new()
        }
    }
}

unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let out = &mut *(lparam.0 as *mut Vec<WindowInfo>);
    if !IsWindowVisible(hwnd).as_bool() {
        return true.into();
    }
    if GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.0.is_null()) {
        return true.into();
    }
    if GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
        return true.into();
    }
    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 {
        return true.into();
    }
    let mut buf = vec![0u16; len as usize + 1];
    let n = GetWindowTextW(hwnd, &mut buf);
    if n <= 0 {
        return true.into();
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    out.push(WindowInfo {
        hwnd: hwnd.0 as isize,
        title: String::from_utf16_lossy(&buf[..n as usize]),
        exe_path: image_path(pid),
    });
    true.into()
}

/// Visible, titled, top-level windows (taskbar-like apps).
pub fn visible_windows() -> Vec<WindowInfo> {
    let mut out: Vec<WindowInfo> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

/// Asks a window to close (WM_CLOSE): the app may prompt to save. Never forces.
pub fn post_close(hwnd: isize) -> bool {
    unsafe {
        PostMessageW(
            Some(HWND(hwnd as *mut c_void)),
            WM_CLOSE,
            WPARAM(0),
            LPARAM(0),
        )
        .is_ok()
    }
}

/// Owns a process and everything it spawns. Dropping it while still armed
/// kills the whole tree (the runner drops the tool future on Stop).
pub struct ProcessTree {
    job: Option<HANDLE>,
    pid: u32,
    armed: bool,
}

// A job HANDLE is a kernel object id usable from any thread.
unsafe impl Send for ProcessTree {}
unsafe impl Sync for ProcessTree {}

impl ProcessTree {
    /// Puts the already-spawned process `pid` in a kill-on-close job. If that
    /// fails, `kill` falls back to `taskkill /T /F`.
    pub fn adopt(pid: u32) -> Self {
        let job = unsafe { Self::make_job(pid) };
        Self {
            job,
            pid,
            armed: true,
        }
    }

    unsafe fn make_job(pid: u32) -> Option<HANDLE> {
        let job = CreateJobObjectW(None, windows::core::PCWSTR::null()).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let set = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const c_void,
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        let proc = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, false, pid);
        let assigned = match proc {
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

    /// Kills the whole tree now.
    pub fn kill(&self) {
        match self.job {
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

    /// The command finished normally: leave anything it started running.
    pub fn disarm(&mut self) {
        self.armed = false;
        if let Some(job) = self.job.take() {
            unsafe {
                let info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                let _ = SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const c_void,
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                let _ = CloseHandle(job);
            }
        }
    }
}

impl Drop for ProcessTree {
    fn drop(&mut self) {
        if self.armed {
            self.kill();
        }
        if let Some(job) = self.job.take() {
            unsafe {
                let _ = CloseHandle(job);
            }
        }
    }
}
