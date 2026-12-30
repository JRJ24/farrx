//! Validation of everything the user types for a connector (S10) and the choice of which
//! programs may be launched.
//!
//! stdio command policy (documented in the README): never a shell string. Either
//! (a) an ABSOLUTE path to an existing `.exe`, `.cmd` or `.bat` (drive-letter path, no `..`,
//! no shell metacharacters), or (b) one of `npx`, `node`, `uvx`, `python`, resolved to an
//! absolute path from fixed trusted install folders only (never from the current directory
//! or an arbitrary PATH entry, which could hold a planted program).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use url::Url;

use super::{Connector, ConnectorInput, ConnectorKind, EnvVar};
use crate::policy::purchase::is_financial_url;

pub const MAX_CONNECTORS: usize = 20;
const MAX_ARGS: usize = 32;
const MAX_ARG_LEN: usize = 500;
const MAX_ENV: usize = 20;
const MAX_ENV_VALUE: usize = 2000;
pub const MAX_SECRET_LEN: usize = 4000;

/// Bare command names accepted and the file each resolves to.
const BARE_COMMANDS: [(&str, &str); 4] = [
    ("npx", "npx.cmd"),
    ("node", "node.exe"),
    ("uvx", "uvx.exe"),
    ("python", "python.exe"),
];

/// Variables a connector may not override: they decide which programs run.
const RESERVED_ENV: [&str; 6] = [
    "PATH",
    "PATHEXT",
    "COMSPEC",
    "SYSTEMROOT",
    "WINDIR",
    "NODE_OPTIONS",
];

fn env_name_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]{0,63}$").expect("env name regex"))
}

fn drive_path_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Za-z]:\\[^\\]").expect("drive path regex"))
}

fn has_control(s: &str) -> bool {
    s.chars().any(char::is_control)
}

/// Characters that mean something to `cmd.exe` or a shell.
fn has_shell_meta(s: &str) -> bool {
    s.chars()
        .any(|c| matches!(c, '&' | '|' | '<' | '>' | '^' | '%' | '!' | '"' | ';' | '`'))
}

fn len_between(label: &str, v: &str, min: usize, max: usize) -> Result<(), String> {
    let n = v.chars().count();
    if n < min || n > max {
        return Err(format!(
            "«{label}» debe tener entre {min} y {max} caracteres."
        ));
    }
    Ok(())
}

/// `^[a-z][a-z0-9_]{0,23}$`, derived from the display name.
pub fn slugify(name: &str) -> Option<String> {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        let c = if c.is_ascii_alphanumeric() { c } else { '_' };
        if c == '_' && (out.is_empty() || out.ends_with('_')) {
            continue;
        }
        out.push(c);
    }
    let out = out.trim_end_matches('_').to_string();
    if out.is_empty() {
        return None;
    }
    let out = if out.starts_with(|c: char| c.is_ascii_digit()) {
        format!("c{out}")
    } else {
        out
    };
    let out: String = out.chars().take(24).collect();
    Some(out.trim_end_matches('_').to_string())
}

/// Sanitizes a server tool name into a fragment of `[a-z0-9_]`.
fn sanitize_tool(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let s = s.trim_matches('_').to_string();
    if s.is_empty() {
        "tool".into()
    } else {
        s
    }
}

/// `mcp_<slug>_<tool>` matching `^[a-z][a-z0-9_]{1,63}$`; collisions (also with names in
/// `used`) get a numeric suffix. The chosen name is added to `used`.
pub fn agent_tool_name(slug: &str, tool: &str, used: &mut HashSet<String>) -> String {
    let base: String = format!("mcp_{slug}_{}", sanitize_tool(tool))
        .chars()
        .take(64)
        .collect();
    let mut candidate = base.clone();
    let mut n = 2;
    while used.contains(&candidate) {
        let suffix = format!("_{n}");
        let keep: String = base.chars().take(64 - suffix.len()).collect();
        candidate = format!("{keep}{suffix}");
        n += 1;
    }
    used.insert(candidate.clone());
    candidate
}

fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}

/// Fixed install folders programs may be resolved from.
pub fn trusted_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for pf in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(base) = env_dir(pf) {
            dirs.push(base.join("nodejs"));
        }
    }
    if let Some(user) = env_dir("USERPROFILE") {
        dirs.push(user.join(".local").join("bin"));
        dirs.push(user.join(".cargo").join("bin"));
    }
    let mut python_roots = Vec::new();
    if let Some(local) = env_dir("LOCALAPPDATA") {
        python_roots.push(local.join("Programs").join("Python"));
    }
    if let Some(pf) = env_dir("ProgramFiles") {
        python_roots.push(pf);
    }
    for root in python_roots {
        if let Ok(entries) = std::fs::read_dir(&root) {
            let mut found: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("Python3"))
                })
                .collect();
            found.sort();
            found.reverse();
            dirs.extend(found);
        }
    }
    dirs
}

fn has_ext(path: &Path, exts: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| exts.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

/// Resolves the user's command to the absolute program that will be launched.
pub fn resolve_command(command: &str) -> Result<PathBuf, String> {
    let cmd = command.trim();
    len_between("Comando", cmd, 1, 300)?;
    if has_control(cmd) || has_shell_meta(cmd) {
        return Err(
            "El comando contiene caracteres no permitidos (& | < > ^ % ! \" ; `). Indica solo la ruta del programa, sin argumentos."
                .into(),
        );
    }
    let is_bare = !cmd.contains(['\\', '/', ':']);
    if is_bare {
        let lower = cmd.to_lowercase();
        let Some((_, file)) = BARE_COMMANDS.iter().find(|(n, _)| *n == lower) else {
            return Err(
                "Indica la ruta completa del programa (por ejemplo C:\\Program Files\\nodejs\\node.exe) o usa npx, node, uvx o python."
                    .into(),
            );
        };
        return trusted_dirs()
            .into_iter()
            .map(|d| d.join(file))
            .find(|p| p.is_file())
            .ok_or_else(|| {
                format!("No se encontró «{lower}» en las carpetas de instalación de confianza. Instálalo o indica la ruta completa del programa.")
            });
    }
    if !drive_path_re().is_match(cmd) {
        return Err(
            "La ruta debe ser absoluta (por ejemplo C:\\Programas\\servidor.exe); no se admiten rutas relativas ni de red."
                .into(),
        );
    }
    if cmd.split('\\').any(|part| part == ".." || part == ".") || cmd.contains('/') {
        return Err("La ruta no puede contener «..», «.» ni «/».".into());
    }
    let path = PathBuf::from(cmd);
    if !has_ext(&path, &["exe", "cmd", "bat"]) {
        return Err("El programa debe ser un archivo .exe, .cmd o .bat.".into());
    }
    if !path.is_file() {
        return Err("El programa indicado no existe.".into());
    }
    Ok(path)
}

pub fn is_batch(path: &Path) -> bool {
    has_ext(path, &["cmd", "bat"])
}

fn validate_args(args: &[String], batch: bool) -> Result<Vec<String>, String> {
    if args.len() > MAX_ARGS {
        return Err(format!("Demasiados argumentos (máximo {MAX_ARGS})."));
    }
    let mut out = Vec::with_capacity(args.len());
    for a in args {
        if a.chars().count() > MAX_ARG_LEN {
            return Err(format!("Un argumento supera los {MAX_ARG_LEN} caracteres."));
        }
        if has_control(a) {
            return Err("Los argumentos no pueden contener caracteres de control.".into());
        }
        if batch && has_shell_meta(a) {
            return Err(
                "Con programas .cmd, .bat o npx los argumentos no pueden contener & | < > ^ % ! \" ; `."
                    .into(),
            );
        }
        out.push(a.clone());
    }
    Ok(out)
}

fn validate_env(env: &[EnvVar]) -> Result<Vec<EnvVar>, String> {
    if env.len() > MAX_ENV {
        return Err(format!(
            "Demasiadas variables de entorno (máximo {MAX_ENV})."
        ));
    }
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(env.len());
    for v in env {
        let name = v.name.trim().to_string();
        if !env_name_re().is_match(&name) {
            return Err(format!(
                "Nombre de variable no válido: «{name}» (letras, números y _)."
            ));
        }
        let upper = name.to_uppercase();
        if RESERVED_ENV.contains(&upper.as_str()) {
            return Err(format!(
                "La variable «{name}» está reservada y no se puede cambiar."
            ));
        }
        if !seen.insert(upper) {
            return Err(format!("La variable «{name}» está repetida."));
        }
        if v.secret && !v.value.is_empty() {
            return Err(format!(
                "«{name}» es secreta: guarda su valor con «Guardar secreto», no en el formulario."
            ));
        }
        if v.value.chars().count() > MAX_ENV_VALUE || v.value.contains('\0') {
            return Err(format!("El valor de «{name}» no es válido."));
        }
        out.push(EnvVar {
            name,
            value: v.value.clone(),
            secret: v.secret,
        });
    }
    Ok(out)
}

pub fn validate_url(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    len_between("Dirección", raw, 1, 2000)?;
    let parsed = Url::parse(raw).map_err(|_| "La dirección no es una URL válida.".to_string())?;
    if parsed.scheme() != "https" {
        return Err("Solo se admiten direcciones https://.".into());
    }
    if parsed.host_str().is_none_or(str::is_empty)
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err("La dirección no puede incluir usuario ni contraseña.".into());
    }
    if is_financial_url(parsed.as_str()) {
        return Err("Las compras, los pagos y las operaciones bancarias están bloqueados.".into());
    }
    Ok(parsed.to_string())
}

/// Name of the secret an HTTP connector uses for its bearer key.
pub const API_KEY_SECRET: &str = "apiKey";

/// Validates a secret value (trimmed, no control characters).
pub fn validate_secret_value(value: &str) -> Result<String, String> {
    let v = value.trim();
    len_between("Secreto", v, 1, MAX_SECRET_LEN)?;
    if has_control(v) {
        return Err("El secreto no puede contener caracteres de control.".into());
    }
    Ok(v.to_string())
}

/// Validates a connector as typed by the user. `id` is the id to store (new or existing).
pub fn validate_input(input: &ConnectorInput, id: String) -> Result<Connector, String> {
    let name = input.name.trim().to_string();
    len_between("Nombre", &name, 1, 40)?;
    if has_control(&name) {
        return Err("El nombre no puede contener caracteres de control.".into());
    }
    let slug = slugify(&name).ok_or("El nombre debe contener letras o números.")?;
    let (command, args, env, url) = match input.kind {
        ConnectorKind::Stdio => {
            if input.url.as_deref().is_some_and(|u| !u.trim().is_empty()) {
                return Err("Un conector stdio no lleva dirección.".into());
            }
            let cmd = input.command.as_deref().unwrap_or("");
            let resolved = resolve_command(cmd)?;
            let args = validate_args(&input.args, is_batch(&resolved))?;
            let env = validate_env(&input.env)?;
            (Some(cmd.trim().to_string()), args, env, None)
        }
        ConnectorKind::Http => {
            if input
                .command
                .as_deref()
                .is_some_and(|c| !c.trim().is_empty())
                || !input.args.is_empty()
                || !input.env.is_empty()
            {
                return Err("Un conector http no lleva comando, argumentos ni variables.".into());
            }
            let url = validate_url(input.url.as_deref().unwrap_or(""))?;
            (None, vec![], vec![], Some(url))
        }
    };
    Ok(Connector {
        id,
        name,
        slug,
        kind: input.kind,
        command,
        args,
        env,
        url,
        enabled: input.enabled,
    })
}

/// Secret names a connector declares: `apiKey` (http) or its secret env vars (stdio).
pub fn declared_secrets(c: &Connector) -> Vec<String> {
    match c.kind {
        ConnectorKind::Http => vec![API_KEY_SECRET.to_string()],
        ConnectorKind::Stdio => c
            .env
            .iter()
            .filter(|e| e.secret)
            .map(|e| e.name.clone())
            .collect(),
    }
}

/// Key in the OS-encrypted store (`[A-Za-z0-9._-]` only).
pub fn secret_store_key(connector_id: &str, name: &str) -> String {
    format!("connector.{connector_id}.{name}")
}
