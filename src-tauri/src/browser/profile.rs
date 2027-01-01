//! Processes that hold Farrx's dedicated Edge profile (S19, S29).
//!
//! Edge keeps running after its last window is closed (background mode / startup boost) and
//! a running instance owns the profile: a new `msedge.exe --user-data-dir=<profile>` only hands
//! its URL to that instance, and Playwright cannot launch on the locked profile. These helpers
//! find exactly the processes of the Farrx profile and release it.
//!
//! Command lines are read with `NtQueryInformationProcess(ProcessCommandLineInformation)`
//! (Windows 8.1+, same-user processes, `PROCESS_QUERY_LIMITED_INFORMATION`): no PEB reading,
//! no `wmic` (removed from Windows 11 24H2) and no PowerShell process. Only processes whose
//! image name is Edge *and* whose `--user-data-dir` argument equals the Farrx profile are ever
//! touched, so the user's normal Edge is never matched.

use std::ffi::c_void;
use std::path::Path;
use std::time::{Duration, Instant};

use windows::core::BOOL;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, TerminateProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowThreadProcessId, IsWindowVisible, PostMessageW, WM_CLOSE,
};

/// `PROCESSINFOCLASS::ProcessCommandLineInformation`.
const PROCESS_COMMAND_LINE_INFORMATION: u32 = 60;

#[link(name = "ntdll")]
extern "system" {
    fn NtQueryInformationProcess(
        process: HANDLE,
        class: u32,
        info: *mut c_void,
        len: u32,
        ret_len: *mut u32,
    ) -> i32;
}

/// Default image name of the browser (tests use another one).
pub const EDGE_IMAGE: &str = "msedge.exe";

fn command_line(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut need = 0u32;
        let _ = NtQueryInformationProcess(
            h,
            PROCESS_COMMAND_LINE_INFORMATION,
            std::ptr::null_mut(),
            0,
            &mut need,
        );
        let result = if (16..=1 << 20).contains(&need) {
            // u64 elements keep the buffer 8-byte aligned for the UNICODE_STRING header.
            let mut buf = vec![0u64; (need as usize).div_ceil(8) + 1];
            let mut got = 0u32;
            let st = NtQueryInformationProcess(
                h,
                PROCESS_COMMAND_LINE_INFORMATION,
                buf.as_mut_ptr() as *mut c_void,
                (buf.len() * 8) as u32,
                &mut got,
            );
            if st >= 0 {
                // UNICODE_STRING { u16 Length; u16 MaximumLength; PWSTR Buffer } (Buffer points
                // inside `buf`).
                let base = buf.as_ptr() as *const u8;
                let length = *(base as *const u16) as usize;
                let ptr = *(base.add(8) as *const *const u16);
                if ptr.is_null() || length == 0 {
                    Some(String::new())
                } else {
                    Some(String::from_utf16_lossy(std::slice::from_raw_parts(
                        ptr,
                        length / 2,
                    )))
                }
            } else {
                None
            }
        } else {
            None
        };
        let _ = CloseHandle(h);
        result
    }
}

fn norm(p: &str) -> String {
    p.trim()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

/// True when the command line has `--user-data-dir=<profile>` (exactly that directory).
///
/// The flag must start a word (line start, whitespace or a quote before it). Its value runs to
/// the closing quote when the flag itself is quoted (`"--user-data-dir=C:\a b\p"`), otherwise
/// to the next whitespace or quote. Scanning (instead of full `CommandLineToArgvW` parsing) also
/// copes with the odd quoting of `cmd /c ""x.cmd" args"` used by batch files.
pub(crate) fn uses_profile(line: &str, profile: &str) -> bool {
    const FLAG: &str = "--user-data-dir=";
    let want = norm(profile);
    let mut from = 0;
    while let Some(off) = line[from..]
        .char_indices()
        .find(|(i, _)| {
            line.get(from + i..from + i + FLAG.len())
                .is_some_and(|h| h.eq_ignore_ascii_case(FLAG))
        })
        .map(|(i, _)| i)
    {
        let at = from + off;
        let before = line[..at].chars().next_back();
        let start = at + FLAG.len();
        if before.is_none_or(|c| c.is_whitespace() || c == '"') {
            let rest = &line[start..];
            let end = if before == Some('"') {
                rest.find('"')
            } else {
                rest.find(|c: char| c.is_whitespace() || c == '"')
            }
            .unwrap_or(rest.len());
            if norm(&rest[..end]) == want {
                return true;
            }
        }
        from = start;
    }
    false
}

fn snapshot() -> Vec<(u32, String)> {
    let mut out = Vec::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return out;
        };
        let mut e = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut ok = Process32FirstW(snap, &mut e).is_ok();
        while ok {
            let n = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
            out.push((e.th32ProcessID, String::from_utf16_lossy(&e.szExeFile[..n])));
            ok = Process32NextW(snap, &mut e).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    out
}

/// Pids of the `image` processes (Edge) launched with `--user-data-dir=<profile_dir>`.
pub fn profile_processes(profile_dir: &Path, image: &str) -> Vec<u32> {
    let profile = profile_dir.to_string_lossy();
    snapshot()
        .into_iter()
        .filter(|(pid, name)| {
            *pid != std::process::id()
                && name.eq_ignore_ascii_case(image)
                && command_line(*pid).is_some_and(|l| uses_profile(&l, &profile))
        })
        .map(|(pid, _)| pid)
        .collect()
}

struct Targets<'a> {
    pids: &'a [u32],
    visible_only: bool,
    close: bool,
    found: bool,
}

unsafe extern "system" fn each_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let t = &mut *(lparam.0 as *mut Targets);
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if t.pids.contains(&pid) && (!t.visible_only || IsWindowVisible(hwnd).as_bool()) {
        t.found = true;
        if t.close {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
    true.into()
}

fn walk_windows(pids: &[u32], visible_only: bool, close: bool) -> bool {
    let mut t = Targets {
        pids,
        visible_only,
        close,
        found: false,
    };
    unsafe {
        let _ = EnumWindows(Some(each_window), LPARAM(&mut t as *mut _ as isize));
    }
    t.found
}

/// True when any of `pids` owns a visible top-level window.
pub fn has_visible_window(pids: &[u32]) -> bool {
    !pids.is_empty() && walk_windows(pids, true, false)
}

fn terminate(pid: u32) {
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_TERMINATE, false, pid) {
            let _ = TerminateProcess(h, 1);
            let _ = CloseHandle(h);
        }
    }
}

/// Frees the profile: WM_CLOSE to the top-level windows of its processes, waits up to `grace`
/// for them to exit, then terminates what is left. Only processes of this profile. Returns the
/// pids that were found (logged by the caller).
pub fn release_profile(profile_dir: &Path, image: &str, grace: Duration) -> Vec<u32> {
    let found = profile_processes(profile_dir, image);
    if found.is_empty() {
        return found;
    }
    walk_windows(&found, false, true);
    let end = Instant::now() + grace;
    let mut left = found.clone();
    while !left.is_empty() && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100));
        left = profile_processes(profile_dir, image);
    }
    for pid in left {
        terminate(pid);
    }
    // Termination is asynchronous: give the kernel a moment so the profile is really free.
    let end = Instant::now() + Duration::from_secs(2);
    while Instant::now() < end && !profile_processes(profile_dir, image).is_empty() {
        std::thread::sleep(Duration::from_millis(50));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_only_the_exact_profile_dir() {
        let p = r"C:\Users\a b\AppData\Roaming\com.farrx.app\browser-profile";
        assert!(uses_profile(
            r#""C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe" "--user-data-dir=C:\Users\a b\AppData\Roaming\com.farrx.app\browser-profile" https://x"#,
            p
        ));
        assert!(!uses_profile(
            r"msedge.exe --user-data-dir=C:\Users\a\AppData\Local\Microsoft\Edge\User Data",
            p
        ));
        assert!(!uses_profile(
            r"msedge.exe --user-data-dir=C:\Users\a b\AppData\Roaming\com.farrx.app\browser-profile-2",
            p
        ));
        assert!(!uses_profile(r"msedge.exe https://x", p));
        assert!(!uses_profile(
            r"msedge.exe https://x/?--user-data-dir=C:\p",
            r"C:\p"
        ));
    }

    #[test]
    fn unquoted_and_slash_variants_match() {
        assert!(uses_profile(
            r"msedge.exe --user-data-dir=C:\data\prof --x",
            r"C:\data\prof\"
        ));
        assert!(uses_profile(
            r"msedge.exe --user-data-dir=c:/DATA/prof",
            r"C:\data\prof"
        ));
    }

    #[test]
    fn no_visible_window_for_a_process_without_windows() {
        assert!(!has_visible_window(&[]));
        assert!(!has_visible_window(&[u32::MAX - 1]));
    }
}
