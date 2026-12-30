//! Move, rename and batch move. Destinations are never overwritten.

use std::collections::HashSet;
use std::path::Path;

use futures_util::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::common::*;
use super::FsTool;
use crate::policy::paths::is_inside_folder;
use crate::policy::realpath::validate_file_name;
use crate::policy::Target;
use crate::tools::{Prepared, ToolCtx, ToolResult};
use crate::types::RiskLevel;

const MAX_BATCH: usize = 500;
const LIST_IN_TARGET: usize = 20;
const MOVED_LINES: usize = 100;

pub fn tools() -> Vec<FsTool> {
    vec![
        FsTool {
            name: "fs_move",
            description: "Mueve un archivo o carpeta. «to» es la ruta final completa (incluido el nombre) y NO debe existir: nunca sobrescribe.",
            level: RiskLevel::Modify,
            untrusted: false,
            schema: move_schema,
            prepare: move_prepare,
            run: move_run,
        },
        FsTool {
            name: "fs_rename",
            description: "Cambia el nombre de un archivo o carpeta dentro de su misma carpeta. El nombre nuevo no debe existir.",
            level: RiskLevel::Modify,
            untrusted: false,
            schema: rename_schema,
            prepare: rename_prepare,
            run: move_run,
        },
        FsTool {
            name: "fs_move_batch",
            description: "Mueve hasta 500 archivos/carpetas en UNA sola llamada, con una única confirmación para todo el lote (úsalo para organizar carpetas). Crea las subcarpetas de destino necesarias. Se valida todo antes de mover nada; nunca sobrescribe.",
            level: RiskLevel::Modify,
            untrusted: false,
            schema: batch_schema,
            prepare: batch_prepare,
            run: batch_run,
        },
    ]
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(deny_unknown_fields)]
struct MoveInput {
    from: String,
    to: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameInput {
    path: String,
    new_name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchInput {
    moves: Vec<MoveInput>,
}

#[derive(Deserialize)]
struct BatchPrepared {
    moves: Vec<MoveInput>,
}

fn lc(s: &str) -> String {
    s.to_lowercase()
}

fn move_schema() -> Value {
    json!({"type": "object", "properties": {
        "from": path_prop("Ruta absoluta de origen (debe existir)."),
        "to": path_prop("Ruta absoluta de destino completa (no debe existir).")
    }, "required": ["from", "to"], "additionalProperties": false})
}

fn rename_schema() -> Value {
    json!({"type": "object", "properties": {
        "path": path_prop("Ruta absoluta del archivo o carpeta."),
        "new_name": {"type": "string", "minLength": 1, "maxLength": 255, "description": "Nombre nuevo (sin ruta)."}
    }, "required": ["path", "new_name"], "additionalProperties": false})
}

fn batch_schema() -> Value {
    json!({"type": "object", "properties": {
        "moves": {"type": "array", "minItems": 1, "maxItems": MAX_BATCH, "items": {
            "type": "object", "properties": {
                "from": path_prop("Origen (debe existir)."),
                "to": path_prop("Destino completo (no debe existir; las subcarpetas se crean).")
            }, "required": ["from", "to"], "additionalProperties": false}}
    }, "required": ["moves"], "additionalProperties": false})
}

/// Moves `from` to `to` without ever replacing an existing destination.
fn move_item(from: &str, to: &str) -> Result<(), String> {
    let meta =
        std::fs::symlink_metadata(from).map_err(|_| format!("el origen ya no existe: {from}"))?;
    if present(to) && lc(from) != lc(to) {
        return Err(format!("el destino ya existe: {to}"));
    }
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(e) if meta.is_file() => {
            // Different volume: copy then remove the original.
            std::fs::copy(from, to).map_err(|c| format!("{e}; copia fallida: {c}"))?;
            std::fs::remove_file(from)
                .map_err(|r| format!("copiado, pero no se pudo quitar el origen: {r}"))
        }
        Err(e) => Err(format!("no se pudo mover: {e}")),
    }
}

// ------------------------------------------------------------- move / rename

fn move_prepare(input: &Value) -> Result<Prepared, String> {
    let i: MoveInput = parse(input, "fs_move")?;
    let from = existing(&i.from)?;
    refuse_drive_root(&from)?;
    let to = resolve_dest(&i.to)?;
    if present(&to) {
        return Err(format!("«{to}» ya existe; no se sobrescribe."));
    }
    if is_inside_folder(&to, &from) {
        return Err("No se puede mover una carpeta dentro de sí misma.".into());
    }
    Ok(Prepared {
        action: "Mover".into(),
        target: format!("{from} → {to}"),
        targets: vec![Target::Path(from.clone()), Target::Path(to.clone())],
        input: json!({"from": from, "to": to}),
        action_text: None,
    })
}

fn resolve_dest(to: &str) -> Result<String, String> {
    check_len(to)?;
    crate::policy::realpath::resolve_for_create(to)
}

fn rename_prepare(input: &Value) -> Result<Prepared, String> {
    let i: RenameInput = parse(input, "fs_rename")?;
    validate_file_name(&i.new_name)?;
    let from = existing(&i.path)?;
    refuse_drive_root(&from)?;
    let parent = Path::new(&from)
        .parent()
        .ok_or_else(|| format!("«{from}» no se puede renombrar."))?
        .to_string_lossy()
        .trim_end_matches('\\')
        .to_string();
    let to = format!("{parent}\\{}", i.new_name);
    if from == to {
        return Err("El elemento ya tiene ese nombre.".into());
    }
    if present(&to) && lc(&from) != lc(&to) {
        return Err(format!("«{to}» ya existe; no se sobrescribe."));
    }
    Ok(Prepared {
        action: "Renombrar".into(),
        target: format!("{from} → {to}"),
        targets: vec![Target::Path(from.clone()), Target::Path(to.clone())],
        input: json!({"from": from, "to": to}),
        action_text: None,
    })
}

fn move_run<'a>(p: &'a Prepared, _ctx: &'a ToolCtx) -> BoxFuture<'a, ToolResult> {
    Box::pin(async move {
        let Ok(i) = parse::<MoveInput>(&p.input, "fs_move") else {
            return ToolResult::err("Parámetros no válidos.");
        };
        match move_item(&i.from, &i.to) {
            Ok(()) if present(&i.to) => ToolResult::ok(format!("Movido: {} → {}", i.from, i.to)),
            Ok(()) => ToolResult::err("La operación terminó pero el destino no aparece."),
            Err(e) => ToolResult::err(format!("No se movió: {e}")),
        }
    })
}

// --------------------------------------------------------------------- batch

fn batch_prepare(input: &Value) -> Result<Prepared, String> {
    let i: BatchInput = parse(input, "fs_move_batch")?;
    if i.moves.is_empty() || i.moves.len() > MAX_BATCH {
        return Err(format!(
            "El lote debe tener entre 1 y {MAX_BATCH} movimientos."
        ));
    }
    let mut moves: Vec<MoveInput> = Vec::new();
    let mut new_dirs: Vec<String> = Vec::new();
    let (mut froms, mut tos, mut dir_set) = (HashSet::new(), HashSet::new(), HashSet::new());
    for (n, m) in i.moves.iter().enumerate() {
        let err = |e: String| format!("Movimiento {}: {e}", n + 1);
        let from = existing(&m.from).map_err(err)?;
        refuse_drive_root(&from).map_err(err)?;
        let dest = resolve_deep(&m.to).map_err(err)?;
        if present(&dest.path) {
            return Err(err(format!(
                "«{}» ya existe; no se sobrescribe.",
                dest.path
            )));
        }
        if is_inside_folder(&dest.path, &from) {
            return Err(err(
                "no se puede mover una carpeta dentro de sí misma.".into()
            ));
        }
        if !froms.insert(lc(&from)) {
            return Err(err(format!("«{from}» aparece más de una vez como origen.")));
        }
        if !tos.insert(lc(&dest.path)) {
            return Err(err(format!(
                "«{}» aparece más de una vez como destino.",
                dest.path
            )));
        }
        for d in dest.new_dirs {
            if dir_set.insert(lc(&d)) {
                new_dirs.push(d);
            }
        }
        moves.push(MoveInput {
            from,
            to: dest.path,
        });
    }
    for m in &moves {
        if froms.contains(&lc(&m.to)) {
            return Err(format!(
                "«{}» es destino y origen a la vez; separa el lote en dos pasos.",
                m.to
            ));
        }
        if dir_set.contains(&lc(&m.to)) {
            return Err(format!(
                "«{}» se usaría como archivo y como carpeta a la vez.",
                m.to
            ));
        }
    }
    let mut targets: Vec<Target> = Vec::new();
    let mut seen = HashSet::new();
    for p in moves
        .iter()
        .flat_map(|m| [&m.from, &m.to])
        .chain(new_dirs.iter())
    {
        if seen.insert(lc(p)) {
            targets.push(Target::Path(p.clone()));
        }
    }
    let mut lines: Vec<String> = moves
        .iter()
        .take(LIST_IN_TARGET)
        .map(|m| format!("{} → {}", m.from, m.to))
        .collect();
    if moves.len() > LIST_IN_TARGET {
        lines.push(format!(
            "… y {} más (la lista completa está en los detalles)",
            moves.len() - LIST_IN_TARGET
        ));
    }
    Ok(Prepared {
        action: format!(
            "Mover {} elementos{}",
            moves.len(),
            if new_dirs.is_empty() {
                String::new()
            } else {
                format!(" (crea {} carpetas)", new_dirs.len())
            }
        ),
        target: format!("{} movimientos:\n{}", moves.len(), lines.join("\n")),
        targets,
        input: json!({"moves": moves, "create_folders": new_dirs}),
        action_text: None,
    })
}

fn batch_run<'a>(p: &'a Prepared, ctx: &'a ToolCtx) -> BoxFuture<'a, ToolResult> {
    Box::pin(async move {
        let Ok(b) = parse::<BatchPrepared>(&p.input, "fs_move_batch") else {
            return ToolResult::err("Parámetros no válidos.");
        };
        let total = b.moves.len();
        let (mut moved, mut skipped): (Vec<String>, Vec<String>) = (vec![], vec![]);
        let mut cancelled = false;
        for m in &b.moves {
            if ctx.cancel.is_cancelled() {
                cancelled = true;
                break;
            }
            let res = match Path::new(&m.to).parent() {
                Some(parent) => std::fs::create_dir_all(parent)
                    .map_err(|e| format!("no se pudo crear la carpeta de destino: {e}"))
                    .and_then(|_| move_item(&m.from, &m.to)),
                None => Err("destino no válido".to_string()),
            };
            match res {
                Ok(()) => moved.push(format!("movido: {} → {}", m.from, m.to)),
                Err(e) => skipped.push(format!("omitido: {} → {e}", m.from)),
            }
        }
        let mut out = format!(
            "Movidos: {} de {total}. Omitidos: {}.",
            moved.len(),
            skipped.len()
        );
        if cancelled {
            out = format!(
                "Operación cancelada por el usuario. {out} Quedan {} sin procesar.",
                total - moved.len() - skipped.len()
            );
        }
        if !skipped.is_empty() {
            out.push('\n');
            out.push_str(&clip_note(skipped.clone(), MOVED_LINES));
        }
        if !moved.is_empty() {
            out.push('\n');
            out.push_str(&clip_note(moved.clone(), MOVED_LINES));
        }
        if cancelled || (moved.is_empty() && !skipped.is_empty()) {
            ToolResult::err(out)
        } else {
            ToolResult::ok(out)
        }
    })
}
