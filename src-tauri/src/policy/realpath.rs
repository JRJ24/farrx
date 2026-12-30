//! Resolve a user/model supplied path to the real on-disk path BEFORE the
//! PolicyEngine checks it. This defeats 8.3 short names (`C:\PROGRA~1`),
//! symlinks and junctions that would otherwise point outside an allowed folder.
//! Every fs/shell tool must call these helpers in `prepare()` and pass the
//! returned path both to the policy (as a Target) and to the operation.

use std::path::{Path, PathBuf};

use super::paths::normalize_windows_path;

/// Strip the `\\?\` prefix that `canonicalize` adds on Windows. UNC results
/// (`\\?\UNC\...`) are rejected: network paths are never allowed.
fn strip_verbatim(p: &Path) -> Result<String, String> {
    let s = p.to_string_lossy().to_string();
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        if rest.starts_with("UNC\\") {
            return Err("Las rutas de red no están permitidas.".into());
        }
        return Ok(rest.to_string());
    }
    Ok(s)
}

fn syntactic_check(input: &str) -> Result<(), String> {
    if normalize_windows_path(input).is_none() {
        return Err(format!(
            "Ruta no válida: \"{input}\". Usa una ruta absoluta como C:\\Users\\..."
        ));
    }
    Ok(())
}

/// Real path of an existing file or folder.
pub fn resolve_existing(input: &str) -> Result<String, String> {
    syntactic_check(input)?;
    let canon = std::fs::canonicalize(input.trim())
        .map_err(|e| format!("No se encontró \"{input}\": {e}"))?;
    strip_verbatim(&canon)
}

/// Real path for something that will be created: the parent must exist and is
/// resolved; the final component must be a plain file/folder name.
pub fn resolve_for_create(input: &str) -> Result<String, String> {
    syntactic_check(input)?;
    let raw = PathBuf::from(input.trim().replace('/', "\\"));
    let name = raw
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .ok_or_else(|| format!("Ruta no válida: \"{input}\"."))?;
    validate_file_name(&name)?;
    let parent = raw
        .parent()
        .ok_or_else(|| format!("Ruta no válida: \"{input}\"."))?;
    let parent_real = resolve_existing(&parent.to_string_lossy())?;
    Ok(format!("{}\\{}", parent_real.trim_end_matches('\\'), name))
}

/// Windows file name rules (no separators, reserved characters, reserved device names, trailing dot/space).
pub fn validate_file_name(name: &str) -> Result<(), String> {
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let bad = name.is_empty()
        || name == "."
        || name == ".."
        || name.len() > 255
        || name.ends_with('.')
        || name.ends_with(' ')
        || name.chars().any(|c| {
            matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || (c as u32) < 32
        });
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    if bad || RESERVED.contains(&stem.as_str()) {
        return Err(format!("Nombre de archivo no válido: \"{name}\"."));
    }
    Ok(())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("farrx-realpath-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn resolves_existing_paths_without_verbatim_prefix() {
        let dir = scratch();
        let file = dir.join("a.txt");
        std::fs::write(&file, "x").unwrap();
        let real = resolve_existing(&file.to_string_lossy()).unwrap();
        assert!(!real.starts_with(r"\\?\"), "{real}");
        assert!(real.to_lowercase().ends_with("a.txt"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn traversal_is_resolved_to_the_real_location() {
        let dir = scratch();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let sneaky = format!("{}\\sub\\..\\..", dir.to_string_lossy());
        let real = resolve_existing(&sneaky).unwrap();
        assert_eq!(
            real.to_lowercase(),
            strip_verbatim(&std::fs::canonicalize(std::env::temp_dir()).unwrap())
                .unwrap()
                .to_lowercase()
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn create_targets_resolve_the_parent_and_keep_the_name() {
        let dir = scratch();
        let target = format!("{}\\nuevo.txt", dir.to_string_lossy());
        let real = resolve_for_create(&target).unwrap();
        assert!(real.to_lowercase().ends_with("\\nuevo.txt"));
        assert!(
            resolve_for_create(&format!("{}\\no-existe\\x.txt", dir.to_string_lossy())).is_err()
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_relative_unc_and_bad_names() {
        assert!(resolve_existing("Docs\\a.txt").is_err());
        assert!(resolve_existing(r"\\server\share\a.txt").is_err());
        for bad in ["CON", "a:b", "x?", "fin.", "fin ", "..", ""] {
            assert!(validate_file_name(bad).is_err(), "{bad}");
        }
        assert!(validate_file_name("informe final.pdf").is_ok());
    }
}
