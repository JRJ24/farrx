//! Shared helpers for the file tools.

use std::fs::Metadata;
use std::path::Path;
use std::time::SystemTime;

use regex::Regex;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::policy::paths::normalize_windows_path;
use crate::policy::realpath::{resolve_existing, resolve_for_create, validate_file_name};

pub const MAX_PATH_CHARS: usize = 1024;

pub fn parse<T: for<'de> Deserialize<'de>>(input: &Value, what: &str) -> Result<T, String> {
    serde_json::from_value(input.clone())
        .map_err(|_| format!("Parámetros no válidos para «{what}»: revisa los campos y sus tipos."))
}

pub fn check_len(path: &str) -> Result<(), String> {
    if path.trim().is_empty() || path.chars().count() > MAX_PATH_CHARS {
        return Err(format!(
            "La ruta debe tener entre 1 y {MAX_PATH_CHARS} caracteres."
        ));
    }
    Ok(())
}

pub fn existing(path: &str) -> Result<String, String> {
    check_len(path)?;
    resolve_existing(path)
}

pub fn existing_dir(path: &str) -> Result<String, String> {
    let real = existing(path)?;
    if !Path::new(&real).is_dir() {
        return Err(format!("«{real}» no es una carpeta."));
    }
    Ok(real)
}

pub fn existing_file(path: &str) -> Result<String, String> {
    let real = existing(path)?;
    if !Path::new(&real).is_file() {
        return Err(format!("«{real}» es una carpeta, no un archivo."));
    }
    Ok(real)
}

/// True if something (even a broken link) exists at `path`.
pub fn present(path: &str) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

fn changed(path: &str) -> String {
    format!(
        "La ruta «{path}» cambió desde la confirmación (una carpeta o un enlace fue reemplazado); se cancela la operación por seguridad."
    )
}

/// TOCTOU guard (S7): `execute()` must not act on a path whose real location is no longer the
/// one that was prepared, confirmed and checked by the policy. For a path that exists, its real
/// path must still equal the prepared one (case-insensitive); for one that does not exist yet
/// (a create target) the deepest existing ancestor must still resolve to itself.
pub fn recheck(prepared: &str) -> Result<(), String> {
    if present(prepared) {
        return match resolve_existing(prepared) {
            Ok(real) if real.to_lowercase() == prepared.to_lowercase() => Ok(()),
            _ => Err(changed(prepared)),
        };
    }
    let mut cur = Path::new(prepared).parent();
    while let Some(a) = cur {
        if a.exists() {
            let a = a.to_string_lossy();
            return match resolve_existing(&a) {
                Ok(real) if real.to_lowercase() == a.to_lowercase() => Ok(()),
                _ => Err(changed(prepared)),
            };
        }
        cur = a.parent();
    }
    Err(changed(prepared))
}

/// Drive roots (`C:\`) are never valid sources for move/rename/delete.
pub fn refuse_drive_root(real: &str) -> Result<(), String> {
    if normalize_windows_path(real).is_some_and(|n| n.len() <= 3) {
        return Err(format!(
            "«{real}» es la raíz de una unidad; no se permite esta operación sobre ella."
        ));
    }
    Ok(())
}

#[cfg(windows)]
pub fn is_link(meta: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const REPARSE_POINT: u32 = 0x400;
    meta.file_attributes() & REPARSE_POINT != 0
}

#[cfg(not(windows))]
pub fn is_link(meta: &Metadata) -> bool {
    meta.file_type().is_symlink()
}

pub fn kind(meta: &Metadata) -> &'static str {
    if is_link(meta) {
        "enlace"
    } else if meta.is_dir() {
        "carpeta"
    } else {
        "archivo"
    }
}

pub fn fmt_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < KB * KB {
        format!("{:.1} KB", b / KB)
    } else if b < KB * KB * KB {
        format!("{:.1} MB", b / (KB * KB))
    } else {
        format!("{:.1} GB", b / (KB * KB * KB))
    }
}

pub fn fmt_time(t: std::io::Result<SystemTime>) -> String {
    match t {
        Ok(t) => chrono::DateTime::<chrono::Local>::from(t)
            .format("%Y-%m-%d %H:%M")
            .to_string(),
        Err(_) => "?".into(),
    }
}

/// Case-insensitive name filter: glob if it has `*`/`?`, substring otherwise.
pub struct NameFilter(Option<Regex>);

impl NameFilter {
    pub fn new(pattern: Option<&str>) -> Result<Self, String> {
        let Some(p) = pattern.map(str::trim).filter(|p| !p.is_empty()) else {
            return Ok(Self(None));
        };
        if p.chars().count() > 100 {
            return Err("El patrón no puede superar los 100 caracteres.".into());
        }
        let re = if p.contains('*') || p.contains('?') {
            let mut s = String::from("(?is)^");
            for c in p.chars() {
                match c {
                    '*' => s.push_str(".*"),
                    '?' => s.push('.'),
                    c => s.push_str(&regex::escape(&c.to_string())),
                }
            }
            s.push('$');
            s
        } else {
            format!("(?i){}", regex::escape(p))
        };
        Regex::new(&re)
            .map(|r| Self(Some(r)))
            .map_err(|_| "Patrón no válido.".to_string())
    }

    pub fn matches(&self, name: &str) -> bool {
        self.0.as_ref().is_none_or(|r| r.is_match(name))
    }
}

pub struct Resolved {
    pub path: String,
    /// Intermediate folders that do not exist yet (outermost first), excluding the final component.
    pub new_dirs: Vec<String>,
}

/// Resolves a path to create, allowing missing intermediate folders. The returned path is the
/// real location of the deepest existing ancestor plus validated plain names.
pub fn resolve_deep(input: &str) -> Result<Resolved, String> {
    check_len(input)?;
    let shallow = resolve_for_create(input);
    if let Ok(path) = shallow {
        return Ok(Resolved {
            path,
            new_dirs: vec![],
        });
    }
    if normalize_windows_path(input).is_none() {
        return shallow.map(|path| Resolved {
            path,
            new_dirs: vec![],
        });
    }
    // Lexically collapse "." and ".." (keeping the original case), then find the deepest ancestor that exists.
    let raw = input.trim().replace('/', "\\");
    let drive = &raw[..2];
    let mut segs: Vec<&str> = Vec::new();
    for s in raw[2..].split('\\') {
        match s {
            "" | "." => {}
            ".." => {
                segs.pop();
            }
            s => segs.push(s),
        }
    }
    let build = |k: usize| format!("{drive}\\{}", segs[..k].join("\\"));
    let k = (0..=segs.len())
        .rev()
        .find(|&k| Path::new(&build(k)).exists())
        .ok_or_else(|| format!("Ruta no válida: \"{input}\"."))?;
    if k == segs.len() {
        return resolve_existing(&build(k)).map(|path| Resolved {
            path,
            new_dirs: vec![],
        });
    }
    let base = resolve_existing(&build(k))?;
    if !Path::new(&base).is_dir() {
        return Err(format!("«{base}» no es una carpeta."));
    }
    let mut cur = base.trim_end_matches('\\').to_string();
    let mut new_dirs = Vec::new();
    for (i, name) in segs[k..].iter().enumerate() {
        validate_file_name(name)?;
        if i > 0 {
            new_dirs.push(cur.clone());
        }
        cur = format!("{cur}\\{name}");
    }
    Ok(Resolved {
        path: cur,
        new_dirs,
    })
}

pub fn path_prop(description: &str) -> Value {
    json!({"type": "string", "minLength": 1, "maxLength": MAX_PATH_CHARS, "description": description})
}

/// Keeps outputs short for the model.
pub fn clip_note(lines: Vec<String>, max: usize) -> String {
    let n = lines.len();
    let mut out = lines.into_iter().take(max).collect::<Vec<_>>().join("\n");
    if n > max {
        out.push_str(&format!("\n… y {} más (salida truncada).", n - max));
    }
    out
}
