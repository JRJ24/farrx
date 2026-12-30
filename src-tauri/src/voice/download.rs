//! Model download: only from the pinned URL, SHA-256 verified, partial files never survive.

use std::path::{Path, PathBuf};

use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio_util::sync::CancellationToken;

use super::manifest::ModelFile;

pub const CANCELLED: &str = "Descarga cancelada.";

pub fn final_path(dir: &Path, file: &ModelFile) -> PathBuf {
    dir.join(&file.path)
}

pub async fn is_installed(dir: &Path, file: &ModelFile) -> bool {
    matches!(tokio::fs::metadata(final_path(dir, file)).await, Ok(m) if m.is_file() && m.len() == file.size)
}

/// Downloads one file to `<final>.part`, verifies size and SHA-256, then renames it.
/// On any failure or cancellation the partial file is removed.
pub async fn fetch_file(
    client: &reqwest::Client,
    base_url: &str,
    dir: &Path,
    file: &ModelFile,
    on_chunk: &(dyn Fn(u64) + Send + Sync),
    cancel: &CancellationToken,
) -> Result<(), String> {
    let dest = final_path(dir, file);
    let part = PathBuf::from(format!("{}.part", dest.display()));
    let result = fetch_inner(client, base_url, &dest, &part, file, on_chunk, cancel).await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&part).await;
    }
    result
}

async fn fetch_inner(
    client: &reqwest::Client,
    base_url: &str,
    dest: &Path,
    part: &Path,
    file: &ModelFile,
    on_chunk: &(dyn Fn(u64) + Send + Sync),
    cancel: &CancellationToken,
) -> Result<(), String> {
    if let Some(parent) = dest.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|e| format!("No se pudo crear la carpeta del modelo: {e}"))?;
    }
    let url = format!("{}/{}", base_url.trim_end_matches('/'), file.path);
    let resp = tokio::select! {
        _ = cancel.cancelled() => return Err(CANCELLED.into()),
        r = client.get(&url).send() => r.map_err(|e| format!("No se pudo descargar el modelo: {e}"))?,
    };
    if !resp.status().is_success() {
        return Err(format!(
            "La descarga del modelo falló (HTTP {}).",
            resp.status().as_u16()
        ));
    }
    let mut out = tokio::fs::File::create(part)
        .await
        .map_err(|e| format!("No se pudo escribir el modelo: {e}"))?;
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    let mut stream = resp.bytes_stream();
    loop {
        let next = tokio::select! {
            _ = cancel.cancelled() => return Err(CANCELLED.into()),
            n = stream.next() => n,
        };
        let Some(chunk) = next else { break };
        let chunk = chunk.map_err(|e| format!("Se interrumpió la descarga del modelo: {e}"))?;
        total += chunk.len() as u64;
        if total > file.size {
            return Err(format!(
                "El archivo {} es más grande de lo esperado.",
                file.path
            ));
        }
        hasher.update(&chunk);
        out.write_all(&chunk)
            .await
            .map_err(|e| format!("No se pudo escribir el modelo: {e}"))?;
        on_chunk(chunk.len() as u64);
    }
    out.flush()
        .await
        .map_err(|e| format!("No se pudo escribir el modelo: {e}"))?;
    drop(out);
    if total != file.size {
        return Err(format!("El archivo {} está incompleto.", file.path));
    }
    let digest: String = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if digest != file.sha256 {
        return Err(format!(
            "La verificación SHA-256 de {} falló: el archivo descargado no coincide.",
            file.path
        ));
    }
    tokio::fs::rename(part, dest)
        .await
        .map_err(|e| format!("No se pudo instalar el modelo: {e}"))
}
