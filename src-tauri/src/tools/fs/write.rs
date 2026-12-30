//! Creating folders and files. Creating a NEW file is `modify`; replacing an existing one is a
//! separate tool (`fs_overwrite`) with level `dangerous`, because a tool's level is static.

use std::io::Write;

use futures_util::future::BoxFuture;
use serde::Deserialize;
use serde_json::{json, Value};

use super::common::*;
use super::FsTool;
use crate::policy::realpath::resolve_for_create;
use crate::policy::Target;
use crate::tools::{Prepared, ToolCtx, ToolResult};
use crate::types::RiskLevel;

const MAX_CONTENT: usize = 1024 * 1024;

pub fn tools() -> Vec<FsTool> {
    vec![
        FsTool {
            name: "fs_create_folder",
            description: "Crea una carpeta nueva (la carpeta contenedora debe existir y estar autorizada).",
            level: RiskLevel::Modify,
            untrusted: false,
            schema: folder_schema,
            prepare: folder_prepare,
            run: folder_run,
        },
        FsTool {
            name: "fs_write_new",
            description: "Crea un archivo de texto NUEVO (máximo 1 MB). Falla si el archivo ya existe; para reemplazarlo usa fs_overwrite.",
            level: RiskLevel::Modify,
            untrusted: false,
            schema: write_schema,
            prepare: new_prepare,
            run: new_run,
        },
        FsTool {
            name: "fs_overwrite",
            description: "SOBRESCRIBE un archivo de texto que ya existe con contenido nuevo (máximo 1 MB). Siempre pide confirmación al usuario.",
            level: RiskLevel::Dangerous,
            untrusted: false,
            schema: write_schema,
            prepare: overwrite_prepare,
            run: overwrite_run,
        },
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathInput {
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteInput {
    path: String,
    content: String,
}

fn folder_schema() -> Value {
    json!({"type": "object", "properties": {"path": path_prop("Ruta absoluta de la carpeta a crear.")},
        "required": ["path"], "additionalProperties": false})
}

fn write_schema() -> Value {
    json!({"type": "object", "properties": {
        "path": path_prop("Ruta absoluta del archivo."),
        "content": {"type": "string", "maxLength": MAX_CONTENT, "description": "Contenido de texto (máximo 1 MB)."}
    }, "required": ["path", "content"], "additionalProperties": false})
}

fn folder_prepare(input: &Value) -> Result<Prepared, String> {
    let i: PathInput = parse(input, "fs_create_folder")?;
    check_len(&i.path)?;
    let real = resolve_for_create(&i.path)?;
    Ok(Prepared {
        input: json!({"path": real}),
        action: "Crear carpeta".into(),
        target: real.clone(),
        targets: vec![Target::Path(real)],
        action_text: None,
    })
}

fn folder_run<'a>(p: &'a Prepared, _ctx: &'a ToolCtx) -> BoxFuture<'a, ToolResult> {
    Box::pin(async move {
        let Ok(i) = parse::<PathInput>(&p.input, "fs_create_folder") else {
            return ToolResult::err("Parámetros no válidos.");
        };
        if let Err(e) = recheck(&i.path) {
            return ToolResult::err(e);
        }
        let path = std::path::Path::new(&i.path);
        if path.is_dir() {
            return ToolResult::ok(format!("La carpeta ya existe: {}", i.path));
        }
        if present(&i.path) {
            return ToolResult::err(format!("Ya existe un archivo con ese nombre: {}", i.path));
        }
        match std::fs::create_dir(path) {
            Ok(()) => ToolResult::ok(format!("Carpeta creada: {}", i.path)),
            Err(e) => ToolResult::err(format!("No se pudo crear la carpeta: {e}")),
        }
    })
}

fn check_content(c: &str) -> Result<(), String> {
    if c.len() > MAX_CONTENT {
        return Err("El contenido supera el máximo de 1 MB.".into());
    }
    Ok(())
}

fn new_prepare(input: &Value) -> Result<Prepared, String> {
    let i: WriteInput = parse(input, "fs_write_new")?;
    check_len(&i.path)?;
    check_content(&i.content)?;
    let real = resolve_for_create(&i.path)?;
    if present(&real) {
        return Err(format!(
            "«{real}» ya existe; no se sobrescribe. Para reemplazarlo usa fs_overwrite."
        ));
    }
    Ok(Prepared {
        action: format!("Crear archivo nuevo ({})", fmt_size(i.content.len() as u64)),
        target: real.clone(),
        targets: vec![Target::Path(real.clone())],
        input: json!({"path": real, "content": i.content}),
        action_text: None,
    })
}

fn new_run<'a>(p: &'a Prepared, _ctx: &'a ToolCtx) -> BoxFuture<'a, ToolResult> {
    Box::pin(async move {
        let Ok(i) = parse::<WriteInput>(&p.input, "fs_write_new") else {
            return ToolResult::err("Parámetros no válidos.");
        };
        if let Err(e) = recheck(&i.path) {
            return ToolResult::err(e);
        }
        let res = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&i.path)
            .and_then(|mut f| f.write_all(i.content.as_bytes()));
        match res {
            Ok(()) => ToolResult::ok(format!(
                "Archivo creado: {} ({})",
                i.path,
                fmt_size(i.content.len() as u64)
            )),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                ToolResult::err(format!("«{}» ya existe; no se sobrescribe.", i.path))
            }
            Err(e) => ToolResult::err(format!("No se pudo crear el archivo: {e}")),
        }
    })
}

fn overwrite_prepare(input: &Value) -> Result<Prepared, String> {
    let i: WriteInput = parse(input, "fs_overwrite")?;
    check_content(&i.content)?;
    let real = existing_file(&i.path)?;
    let old = std::fs::metadata(&real).map(|m| m.len()).unwrap_or(0);
    Ok(Prepared {
        action: format!(
            "SOBRESCRIBIR archivo existente ({} → {})",
            fmt_size(old),
            fmt_size(i.content.len() as u64)
        ),
        target: real.clone(),
        targets: vec![Target::Path(real.clone())],
        input: json!({"path": real, "content": i.content}),
        action_text: None,
    })
}

fn overwrite_run<'a>(p: &'a Prepared, _ctx: &'a ToolCtx) -> BoxFuture<'a, ToolResult> {
    Box::pin(async move {
        let Ok(i) = parse::<WriteInput>(&p.input, "fs_overwrite") else {
            return ToolResult::err("Parámetros no válidos.");
        };
        if let Err(e) = recheck(&i.path) {
            return ToolResult::err(e);
        }
        if !std::path::Path::new(&i.path).is_file() {
            return ToolResult::err(format!("«{}» ya no existe como archivo.", i.path));
        }
        match std::fs::write(&i.path, i.content.as_bytes()) {
            Ok(()) => ToolResult::ok(format!(
                "Archivo sobrescrito: {} ({})",
                i.path,
                fmt_size(i.content.len() as u64)
            )),
            Err(e) => ToolResult::err(format!("No se pudo escribir el archivo: {e}")),
        }
    })
}
