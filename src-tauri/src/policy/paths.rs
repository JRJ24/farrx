//! Windows path checks for the folder allowlist.
//! Always uses win32 semantics: the app targets Windows 11 regardless of where tests run.
//! NOTE: callers that touch the disk must pass the realpath (symlinks/junctions resolved);
//! the fs tools (Phase 2) do that before asking the PolicyEngine.

const RESERVED: &[&str] = &[
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
    "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Returns a normalized absolute lowercase path, or `None` if the path is not acceptable.
pub fn normalize_windows_path(input: &str) -> Option<String> {
    let raw = input.trim().replace('/', "\\");
    if raw.is_empty() || raw.contains('\0') {
        return None;
    }
    // Device namespace (\\?\, \\.\) and UNC (\\server) paths are never allowed.
    if raw.starts_with("\\\\") {
        return None;
    }
    // Must be drive-absolute: "C:\..." (or just "C:").
    let b = raw.as_bytes();
    if b.len() < 2 || !b[0].is_ascii_alphabetic() || b[1] != b':' || (b.len() > 2 && b[2] != b'\\')
    {
        return None;
    }
    let rest = &raw[2..];
    // Alternate data streams: any ':' after the drive letter.
    if rest.contains(':') {
        return None;
    }
    let mut parts: Vec<&str> = Vec::new();
    for seg in rest.split('\\') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => {
                // Windows silently strips trailing dots/spaces, and reserved device names
                // are not files: refuse instead of guessing.
                if s.ends_with('.') || s.ends_with(' ') {
                    return None;
                }
                let stem = s.split('.').next().unwrap_or(s).to_lowercase();
                if RESERVED.contains(&stem.as_str()) {
                    return None;
                }
                parts.push(s);
            }
        }
    }
    let drive = (b[0] as char).to_ascii_lowercase();
    let mut out = format!("{drive}:\\");
    out.push_str(&parts.join("\\").to_lowercase());
    Some(out)
}

/// True if `candidate` equals `folder` or is inside it.
pub fn is_inside_folder(candidate: &str, folder: &str) -> bool {
    let (Some(c), Some(f)) = (
        normalize_windows_path(candidate),
        normalize_windows_path(folder),
    ) else {
        return false;
    };
    if c == f {
        return true;
    }
    let prefix = if f.ends_with('\\') {
        f
    } else {
        format!("{f}\\")
    };
    c.starts_with(&prefix)
}

pub fn is_path_allowed(candidate: &str, allowed_folders: &[String]) -> bool {
    allowed_folders
        .iter()
        .any(|f| is_inside_folder(candidate, f))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_case_slashes_and_dots() {
        assert_eq!(
            normalize_windows_path("c:/users/ME/docs/./sub/../a.txt").as_deref(),
            Some("c:\\users\\me\\docs\\a.txt")
        );
        assert_eq!(
            normalize_windows_path("D:\\Proyectos\\").as_deref(),
            Some("d:\\proyectos")
        );
        assert_eq!(normalize_windows_path("C:").as_deref(), Some("c:\\"));
        assert_eq!(
            normalize_windows_path("C:\\..\\..").as_deref(),
            Some("c:\\")
        );
    }

    #[test]
    fn rejects_unacceptable_paths() {
        for p in [
            "",
            "  ",
            "Docs\\a.txt",
            "\\\\server\\share",
            "\\\\?\\C:\\a",
            "\\\\.\\C:\\a",
            "C:a.txt",
            "C:\\a.txt:ads",
            "C:\\a\0b",
            "1:\\a",
            "C:\\Docs\\NUL",
            "C:\\Docs\\con.txt",
            "C:\\Docs.\\a",
            "C:\\Docs \\a",
        ] {
            assert_eq!(normalize_windows_path(p), None, "{p:?}");
        }
    }

    #[test]
    fn sibling_prefix_is_not_inside() {
        assert!(!is_inside_folder(
            "C:\\Users\\me\\Docs2\\x.txt",
            "C:\\Users\\me\\Docs"
        ));
        assert!(is_inside_folder(
            "C:\\Users\\me\\Docs\\x.txt",
            "C:\\Users\\me\\Docs"
        ));
        assert!(is_inside_folder(
            "C:\\Users\\me\\Docs",
            "C:\\Users\\me\\Docs\\"
        ));
    }

    #[test]
    fn drive_root_folder_contains_everything_on_that_drive_only() {
        assert!(is_inside_folder("C:\\a\\b", "C:\\"));
        assert!(!is_inside_folder("D:\\a", "C:\\"));
    }
}
