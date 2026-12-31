//! Updates from GitHub Releases (S27, L14).
//!
//! The endpoint and the public key live in `tauri.conf.json` (`plugins.updater`). The update
//! package is verified against that key before it is installed (tauri-plugin-updater). Nothing
//! is installed without the user's consent: the startup check only notifies, and
//! `updates_install` names the exact version the user accepted.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Emitter as _, Manager as _};
use tauri_plugin_updater::{Update, UpdaterExt};

/// Event channel for the install progress (contract: `UPDATE_PROGRESS_EVENT` in `src/shared/commands.ts`).
pub const PROGRESS_EVENT: &str = "updates-progress";

/// Placeholder in `plugins.updater.endpoints` until the owner/repository is filled in.
pub const ENDPOINT_PLACEHOLDER: &str = "OWNER/REPO";

pub const NOT_CONFIGURED: &str = "Las actualizaciones no están configuradas en esta compilación (falta el repositorio de publicación o la clave pública).";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub available: bool,
    pub version: Option<String>,
    pub notes: Option<String>,
    pub date: Option<String>,
}

impl UpdateInfo {
    pub fn none() -> Self {
        Self {
            available: false,
            version: None,
            notes: None,
            date: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    pub current_version: String,
    pub configured: bool,
    pub auto_check: bool,
    /// Result of the last check (startup or manual) when an update is waiting.
    pub pending: Option<UpdateInfo>,
}

/// Install progress: `phase` is `downloading`, `installing` or `done`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    pub phase: &'static str,
    pub received: u64,
    pub total: Option<u64>,
}

/// Is `plugins.updater` usable? Placeholder endpoints or an empty key mean "no configurado".
pub fn check_configuration(updater: Option<&Value>) -> Result<(), String> {
    let Some(cfg) = updater else {
        return Err(NOT_CONFIGURED.into());
    };
    let endpoints: Vec<&str> = cfg
        .get("endpoints")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let pubkey = cfg.get("pubkey").and_then(Value::as_str).unwrap_or("");
    if endpoints.is_empty()
        || endpoints.iter().any(|e| e.contains(ENDPOINT_PLACEHOLDER))
        || pubkey.trim().is_empty()
    {
        return Err(NOT_CONFIGURED.into());
    }
    Ok(())
}

/// The user accepted one version; refuse to install anything else.
pub fn ensure_consented(found: Option<&str>, accepted: &str) -> Result<(), String> {
    match found {
        Some(v) if v == accepted => Ok(()),
        Some(v) => Err(format!(
            "La versión disponible ahora es {v}, no {accepted}. Busca actualizaciones de nuevo."
        )),
        None => Err("No hay una actualización pendiente. Busca actualizaciones primero.".into()),
    }
}

/// Spanish message for a failed check or download; never exposes internals.
pub fn friendly_error(e: &tauri_plugin_updater::Error) -> String {
    use tauri_plugin_updater::Error as E;
    match e {
        E::ReleaseNotFound => {
            "Todavía no hay versiones publicadas (o el repositorio no es accesible).".into()
        }
        E::EmptyEndpoints => NOT_CONFIGURED.into(),
        E::Reqwest(r) if r.is_connect() || r.is_timeout() || r.is_request() => {
            "No se pudo conectar. Revisa tu conexión a internet e inténtalo de nuevo.".into()
        }
        E::Network(_) | E::Reqwest(_) => {
            "No se pudo descargar la actualización. Inténtalo de nuevo más tarde.".into()
        }
        E::Minisign(_) | E::SignatureUtf8(_) | E::Base64(_) => {
            "La firma de la actualización no es válida: no se instaló.".into()
        }
        _ => "No se pudo completar la actualización. Inténtalo de nuevo más tarde.".into(),
    }
}

// ---------- preference: check at startup ----------

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Prefs {
    auto_check: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self { auto_check: true }
    }
}

/// Default on; an unreadable file means the default.
pub fn load_auto_check(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Prefs>(&s).ok())
        .unwrap_or_default()
        .auto_check
}

pub fn save_auto_check(path: &Path, enabled: bool) -> Result<(), String> {
    let text = serde_json::to_string(&Prefs {
        auto_check: enabled,
    })
    .map_err(|e| e.to_string())?;
    std::fs::write(path, text).map_err(|e| format!("No se pudo guardar la preferencia: {e}"))
}

// ---------- service ----------

pub struct UpdaterState {
    prefs_path: PathBuf,
    pending: Mutex<Option<Update>>,
    installing: AtomicBool,
}

impl UpdaterState {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            prefs_path: data_dir.join("updates.json"),
            pending: Mutex::new(None),
            installing: AtomicBool::new(false),
        }
    }

    pub fn auto_check(&self) -> bool {
        load_auto_check(&self.prefs_path)
    }

    pub fn set_auto_check(&self, enabled: bool) -> Result<(), String> {
        save_auto_check(&self.prefs_path, enabled)
    }

    fn pending_info(&self) -> Option<UpdateInfo> {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(info_of)
    }

    pub fn status(&self, app: &AppHandle) -> UpdateStatus {
        UpdateStatus {
            current_version: app.package_info().version.to_string(),
            configured: configured(app).is_ok(),
            auto_check: self.auto_check(),
            pending: self.pending_info(),
        }
    }

    pub async fn check(&self, app: &AppHandle) -> Result<UpdateInfo, String> {
        configured(app)?;
        let updater = app.updater().map_err(|e| friendly_error(&e))?;
        let found = updater.check().await.map_err(|e| friendly_error(&e))?;
        let mut slot = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        match found {
            Some(update) => {
                let info = info_of(&update);
                *slot = Some(update);
                Ok(info)
            }
            None => {
                *slot = None;
                Ok(UpdateInfo::none())
            }
        }
    }

    /// Downloads, verifies the signature and installs `version` (the one the user accepted).
    /// On Windows the installer closes the app and starts it again.
    pub async fn install(&self, app: &AppHandle, version: &str) -> Result<(), String> {
        let update = {
            let slot = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            ensure_consented(slot.as_ref().map(|u| u.version.as_str()), version)?;
            slot.clone()
        }
        .ok_or("No hay una actualización pendiente.")?;
        if self.installing.swap(true, Ordering::SeqCst) {
            return Err("Ya hay una actualización en curso.".into());
        }
        let mut received: u64 = 0;
        let (chunk_app, done_app) = (app.clone(), app.clone());
        let result = update
            .download_and_install(
                move |chunk, total| {
                    received += chunk as u64;
                    let _ = chunk_app.emit_to(
                        "main",
                        PROGRESS_EVENT,
                        UpdateProgress {
                            phase: "downloading",
                            received,
                            total,
                        },
                    );
                },
                move || {
                    let _ = done_app.emit_to(
                        "main",
                        PROGRESS_EVENT,
                        UpdateProgress {
                            phase: "installing",
                            received: 0,
                            total: None,
                        },
                    );
                },
            )
            .await;
        self.installing.store(false, Ordering::SeqCst);
        result.map_err(|e| friendly_error(&e))?;
        let _ = app.emit_to(
            "main",
            PROGRESS_EVENT,
            UpdateProgress {
                phase: "done",
                received: 0,
                total: None,
            },
        );
        Ok(())
    }
}

fn info_of(u: &Update) -> UpdateInfo {
    UpdateInfo {
        available: true,
        version: Some(u.version.clone()),
        notes: u.body.clone().filter(|b| !b.trim().is_empty()),
        date: u.date.map(|d| d.to_string()),
    }
}

fn configured(app: &AppHandle) -> Result<(), String> {
    check_configuration(app.config().plugins.0.get("updater"))
}

/// Startup check: waits a little, then only records the result and notifies; never installs.
pub async fn startup_check(app: AppHandle) {
    let state = app.state::<UpdaterState>();
    if !state.auto_check() || configured(&app).is_err() {
        return;
    }
    tokio::time::sleep(std::time::Duration::from_secs(20)).await;
    if let Ok(info) = state.check(&app).await {
        if let (true, Some(v)) = (info.available, info.version) {
            use tauri_plugin_notification::NotificationExt;
            let _ = app
                .notification()
                .builder()
                .title("Hay una actualización de Farrx")
                .body(format!(
                    "Versión {v}. Ábrela en Configuración → Actualizaciones."
                ))
                .show();
        }
    }
}

#[cfg(test)]
mod tests;
