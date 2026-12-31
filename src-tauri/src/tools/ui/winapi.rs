//! Window discovery and the "which windows may I touch" rules shared by the UI Automation and
//! screen tools (S7): only windows whose process matches an allowlisted app, never Farrx itself.

use std::path::Path;

use windows::core::{BOOL, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindow, GetWindowLongW, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsWindowVisible, GWL_EXSTYLE, GW_OWNER, WS_EX_TOOLWINDOW,
};

/// A visible top-level window and the executable that owns it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WinInfo {
    pub hwnd: isize,
    pub title: String,
    /// Full path of the owning executable ("" if unreadable).
    pub exe_path: String,
}

pub const FARRX_REFUSAL: &str =
    "Farrx no puede controlar su propia ventana. Elige otra aplicación de la lista permitida.";

fn file_name_lower(p: &str) -> String {
    p.rsplit(['\\', '/']).next().unwrap_or(p).to_lowercase()
}

fn file_stem_lower(p: &str) -> String {
    let name = file_name_lower(p);
    Path::new(&name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or(name)
}

fn looks_like_path(entry: &str) -> bool {
    entry.contains('\\') || entry.contains('/') || entry.contains(':')
}

/// Does the allowlist `entry` (exe name, friendly name or full path) denote the process image `exe_path`?
pub fn entry_matches_exe(entry: &str, exe_path: &str) -> bool {
    if exe_path.is_empty() {
        return false;
    }
    let entry = entry.trim();
    if entry.is_empty() {
        return false;
    }
    if looks_like_path(entry) {
        return entry.replace('/', "\\").eq_ignore_ascii_case(exe_path);
    }
    let e = entry.to_lowercase();
    if e.contains('.') {
        return file_name_lower(exe_path) == e;
    }
    let stem = file_stem_lower(exe_path);
    stem == e || stem == e.replace(' ', "")
}

/// Is `exe_path` the Farrx executable? (`own_exe` is this process's image.)
pub fn is_farrx_exe(exe_path: &str, own_exe: &str) -> bool {
    !exe_path.is_empty()
        && (exe_path.eq_ignore_ascii_case(own_exe) || file_stem_lower(exe_path) == "farrx")
}

/// Does the allowlist entry denote Farrx itself? Such an entry never grants control.
pub fn entry_is_farrx(entry: &str, own_exe: &str) -> bool {
    entry_matches_exe(entry, own_exe) || {
        let e = file_stem_lower(entry.trim());
        e == "farrx"
    }
}

/// The window of the allowlisted app `entry` (optionally whose title contains `title`).
/// Windows come in Z-order (front first), so the front-most match wins.
pub fn pick_window(
    windows: &[WinInfo],
    entry: &str,
    title: Option<&str>,
    own_exe: &str,
) -> Result<WinInfo, String> {
    if entry_is_farrx(entry, own_exe) {
        return Err(FARRX_REFUSAL.into());
    }
    let of_app: Vec<&WinInfo> = windows
        .iter()
        .filter(|w| entry_matches_exe(entry, &w.exe_path) && !is_farrx_exe(&w.exe_path, own_exe))
        .collect();
    if of_app.is_empty() {
        return Err(format!(
            "No hay ninguna ventana abierta de «{entry}». Ábrela primero con apps_open."
        ));
    }
    let wanted = title
        .map(|t| t.trim().to_lowercase())
        .filter(|t| !t.is_empty());
    let found = match &wanted {
        Some(t) => of_app.iter().find(|w| w.title.to_lowercase().contains(t)),
        None => of_app.first(),
    };
    found.map(|w| (*w).clone()).ok_or_else(|| {
        let titles: Vec<String> = of_app
            .iter()
            .take(5)
            .map(|w| format!("«{}»", w.title))
            .collect();
        format!(
            "Ninguna ventana de «{entry}» tiene ese título. Ventanas abiertas: {}.",
            titles.join(", ")
        )
    })
}

pub fn image_path(pid: u32) -> String {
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

pub fn own_exe() -> String {
    std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default()
}

unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let out = &mut *(lparam.0 as *mut Vec<WinInfo>);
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
    out.push(WinInfo {
        hwnd: hwnd.0 as isize,
        title: String::from_utf16_lossy(&buf[..n as usize]),
        exe_path: image_path(pid),
    });
    true.into()
}

/// Visible, titled, top-level windows, front-most first.
pub fn visible_windows() -> Vec<WinInfo> {
    let mut out: Vec<WinInfo> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

/// Finds the window for the allowlisted app `entry`, enforcing the Farrx exclusion.
pub fn find_window(entry: &str, title: Option<&str>) -> Result<WinInfo, String> {
    pick_window(&visible_windows(), entry, title, &own_exe())
}

pub fn hwnd_of(w: &WinInfo) -> HWND {
    HWND(w.hwnd as *mut std::ffi::c_void)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: &str = r"C:\Program Files\Farrx\farrx.exe";

    fn w(title: &str, exe: &str) -> WinInfo {
        WinInfo {
            hwnd: 1,
            title: title.into(),
            exe_path: exe.into(),
        }
    }

    #[test]
    fn entries_match_by_exe_name_friendly_name_or_path() {
        let np = r"C:\Windows\System32\notepad.exe";
        assert!(entry_matches_exe("notepad.exe", np));
        assert!(entry_matches_exe("Notepad.EXE", np));
        assert!(entry_matches_exe("notepad", np));
        assert!(entry_matches_exe(np, np));
        assert!(!entry_matches_exe("calc.exe", np));
        assert!(!entry_matches_exe("note", np));
        assert!(!entry_matches_exe("notepad.exe", ""));
        assert!(entry_matches_exe(
            "Visual Studio Code",
            r"C:\x\VisualStudioCode.exe"
        ));
    }

    #[test]
    fn picks_the_front_window_of_the_allowlisted_app_and_filters_by_title() {
        let ws = [
            w("Calculadora", r"C:\Windows\System32\calc.exe"),
            w("a.txt: Bloc de notas", r"C:\Windows\System32\notepad.exe"),
            w("b.txt: Bloc de notas", r"C:\Windows\System32\notepad.exe"),
        ];
        let first = pick_window(&ws, "notepad.exe", None, OWN).unwrap();
        assert_eq!(first.title, "a.txt: Bloc de notas");
        let b = pick_window(&ws, "notepad.exe", Some("B.TXT"), OWN).unwrap();
        assert_eq!(b.title, "b.txt: Bloc de notas");
        let e = pick_window(&ws, "notepad.exe", Some("zzz"), OWN).unwrap_err();
        assert!(e.contains("Ninguna ventana") && e.contains("a.txt"), "{e}");
        let e = pick_window(&ws, "excel.exe", None, OWN).unwrap_err();
        assert!(e.contains("No hay ninguna ventana"), "{e}");
    }

    #[test]
    fn farrx_own_window_is_never_controlled_even_if_allowlisted() {
        let ws = [w("Farrx", OWN)];
        for entry in ["farrx.exe", "Farrx", OWN, "FARRX"] {
            assert_eq!(
                pick_window(&ws, entry, None, OWN).unwrap_err(),
                FARRX_REFUSAL,
                "{entry}"
            );
        }
        // A window of Farrx is also skipped when another allowlist entry would match its exe.
        assert!(entry_is_farrx("farrx.exe", OWN));
        assert!(!entry_is_farrx("notepad.exe", OWN));
        assert!(is_farrx_exe(r"D:\build\Farrx.exe", OWN));
        assert!(!is_farrx_exe(r"C:\Windows\notepad.exe", OWN));
    }
}
