//! Delete = send to the Recycle Bin (S13). Never a permanent delete.

use futures_util::future::BoxFuture;
use serde::Deserialize;
use serde_json::{json, Value};

use super::common::*;
use super::FsTool;
use crate::policy::paths::normalize_windows_path;
use crate::policy::realpath::resolve_existing;
use crate::policy::Target;
use crate::tools::{Prepared, ToolCtx, ToolResult};
use crate::types::RiskLevel;

pub fn tools() -> Vec<FsTool> {
    vec![FsTool {
        name: "fs_delete",
        description: "Envía un archivo o carpeta a la Papelera de reciclaje (no borra de forma permanente). Siempre pide confirmación al usuario. No se puede usar sobre la raíz de una unidad ni sobre una carpeta autorizada.",
        level: RiskLevel::Dangerous,
        untrusted: false,
        schema,
        prepare,
        run,
    }]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    path: String,
}

fn schema() -> Value {
    json!({"type": "object", "properties": {"path": path_prop("Ruta absoluta del archivo o carpeta.")},
        "required": ["path"], "additionalProperties": false})
}

fn prepare(input: &Value) -> Result<Prepared, String> {
    let i: Input = parse(input, "fs_delete")?;
    let real = existing(&i.path)?;
    refuse_drive_root(&real)?;
    let what = match std::fs::symlink_metadata(&real) {
        Ok(m) if m.is_dir() => "carpeta",
        _ => "archivo",
    };
    Ok(Prepared {
        input: json!({"path": real}),
        action: format!("Enviar {what} a la Papelera"),
        target: real.clone(),
        targets: vec![Target::Path(real)],
        action_text: None,
    })
}

fn is_allowed_root(path: &str, folders: &[String]) -> bool {
    let me = normalize_windows_path(path);
    folders.iter().any(|f| {
        let direct = normalize_windows_path(f);
        let real = resolve_existing(f)
            .ok()
            .and_then(|r| normalize_windows_path(&r));
        me.is_some() && (me == direct || me == real)
    })
}

fn run<'a>(p: &'a Prepared, ctx: &'a ToolCtx) -> BoxFuture<'a, ToolResult> {
    Box::pin(async move {
        let Ok(i) = parse::<Input>(&p.input, "fs_delete") else {
            return ToolResult::err("Parámetros no válidos.");
        };
        if let Err(e) = recheck(&i.path) {
            return ToolResult::err(e);
        }
        if refuse_drive_root(&i.path).is_err() {
            return ToolResult::err("No se puede borrar la raíz de una unidad.");
        }
        if is_allowed_root(&i.path, &ctx.settings.allowed_folders) {
            return ToolResult::err(
                "No se puede borrar una carpeta autorizada en sí misma; borra su contenido por partes.",
            );
        }
        let path = i.path.clone();
        let res = tokio::task::spawn_blocking(move || trash::delete(&path)).await;
        match res {
            Ok(Ok(())) if !present(&i.path) => {
                ToolResult::ok(format!("Enviado a la Papelera: {}", i.path))
            }
            Ok(Ok(())) => ToolResult::err("La Papelera no confirmó el borrado."),
            Ok(Err(e)) => ToolResult::err(format!("No se pudo enviar a la Papelera: {e}")),
            Err(e) => ToolResult::err(format!("Error interno al borrar: {e}")),
        }
    })
}
