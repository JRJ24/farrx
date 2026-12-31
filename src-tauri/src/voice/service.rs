//! What the Tauri commands use (S25): the engine plus the action log (S13/S11), the single
//! in-flight download and transcription, and the Stop switch (S12). No Tauri types here, so
//! everything is testable without a window.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio_util::sync::CancellationToken;

use super::{wav_to_pcm16k, ModelStatus, VoiceEngine};
use crate::storage::{AuditInput, AuditRepo};
use crate::validation::validate_audio_b64;

/// Action-log entry of the model download (the only network access of voice).
pub const DOWNLOAD_ACTION: &str = "Descarga del modelo de voz";

/// Event channel for download progress (contract: `VOICE_PROGRESS_EVENT` in `src/shared/commands.ts`).
pub const PROGRESS_EVENT: &str = "voice-progress";
/// Event the voice shortcut sends to the window (`VOICE_TOGGLE_EVENT`).
pub const TOGGLE_EVENT: &str = "voice-toggle";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum ModelView {
    NotInstalled,
    Downloading { received: u64, total: u64 },
    Ready { size_bytes: u64 },
    Error { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceStatus {
    pub model: ModelView,
    /// What a download would transfer now (0 when the model is ready).
    pub size_to_download_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VoiceProgress {
    pub received: u64,
    pub total: u64,
}

pub struct VoiceService {
    engine: VoiceEngine,
    audit: AuditRepo,
    download: Mutex<Option<CancellationToken>>,
    transcription: Mutex<Option<CancellationToken>>,
}

/// Clears a "slot" (current download or transcription) when the operation ends or is dropped.
struct Slot<'a>(&'a Mutex<Option<CancellationToken>>);

impl<'a> Slot<'a> {
    fn take(
        slot: &'a Mutex<Option<CancellationToken>>,
        busy: &str,
    ) -> Result<(Self, CancellationToken), String> {
        let mut g = slot.lock().unwrap_or_else(|e| e.into_inner());
        if g.is_some() {
            return Err(busy.into());
        }
        let token = CancellationToken::new();
        *g = Some(token.clone());
        Ok((Slot(slot), token))
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
}

/// Worker script like the browser sidecar: the bundled resource, then `FARRX_VOICE_WORKER`,
/// then the repository checkout (dev).
pub fn resolve_worker(
    env: Option<String>,
    resource_dir: Option<&Path>,
    repo_default: PathBuf,
) -> PathBuf {
    if let Some(r) = resource_dir {
        let p = r.join("voice").join("whisper.mjs");
        if p.exists() {
            return p;
        }
    }
    if let Some(p) = env.filter(|p| !p.trim().is_empty()) {
        return PathBuf::from(p);
    }
    repo_default
}

/// The engine as the app runs it: models in `<app_data>/voice-models`; node as the browser
/// sidecar resolves it (bundled first, PATH only in dev builds).
pub fn engine_for_app(data_dir: &Path, resource_dir: Option<&Path>) -> VoiceEngine {
    let node = crate::browser::resolve_node(
        None,
        std::env::var("FARRX_NODE").ok(),
        resource_dir,
        !cfg!(debug_assertions),
    )
    // No node: point at the expected bundled path so the transcription error names it.
    .unwrap_or_else(|_| {
        resource_dir
            .map(|r| r.join("node").join("node.exe"))
            .unwrap_or_else(|| PathBuf::from("node.exe"))
            .to_string_lossy()
            .into_owned()
    });
    let worker = resolve_worker(
        std::env::var("FARRX_VOICE_WORKER").ok(),
        resource_dir,
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("voice")
            .join("whisper.mjs"),
    );
    VoiceEngine::new(data_dir.join("voice-models"), PathBuf::from(node), worker)
}

fn megabytes(bytes: u64) -> String {
    format!("{:.0} MB", bytes as f64 / 1_000_000.0)
}

impl VoiceService {
    pub fn new(engine: VoiceEngine, audit: AuditRepo) -> Self {
        Self {
            engine,
            audit,
            download: Mutex::new(None),
            transcription: Mutex::new(None),
        }
    }

    pub async fn status(&self) -> VoiceStatus {
        let (model, size) = match self.engine.model_status().await {
            ModelStatus::NotInstalled => (ModelView::NotInstalled, self.engine.total_size()),
            ModelStatus::Downloading { received, total } => (
                ModelView::Downloading { received, total },
                total.saturating_sub(received),
            ),
            ModelStatus::Ready { size_bytes } => (ModelView::Ready { size_bytes }, 0),
            ModelStatus::Error(message) => (ModelView::Error { message }, self.engine.total_size()),
        };
        VoiceStatus {
            model,
            size_to_download_bytes: size,
        }
    }

    fn log_download(&self, outcome: &str, detail: String) -> Result<(), String> {
        self.audit
            .append(AuditInput {
                kind: "voice".into(),
                action: DOWNLOAD_ACTION.into(),
                target: Some(self.engine.source_url().to_string()),
                outcome: Some(outcome.into()),
                detail: Some(detail),
                ..Default::default()
            })
            .map_err(|_| "No se pudo registrar la descarga en el registro de acciones.".to_string())
    }

    /// Only after the user accepted the consent dialog. Logged before it starts (nothing
    /// downloads unlogged) and when it ends. `emit` gets throttled progress.
    pub async fn download(&self, emit: impl Fn(VoiceProgress) + Send + Sync) -> Result<(), String> {
        let (_slot, cancel) =
            Slot::take(&self.download, "Ya hay una descarga del modelo en curso.")?;
        let total = self.engine.total_size();
        self.log_download(
            "iniciada",
            format!("Tamaño: {} ({total} bytes)", megabytes(total)),
        )?;
        let last = Mutex::new(None::<Instant>);
        let result = self
            .engine
            .download_model(
                |received, total| {
                    let mut l = last.lock().unwrap_or_else(|e| e.into_inner());
                    let due = l.is_none_or(|t| t.elapsed() >= Duration::from_millis(150));
                    if due || received >= total {
                        *l = Some(Instant::now());
                        emit(VoiceProgress { received, total });
                    }
                },
                cancel,
            )
            .await;
        let (outcome, detail) = match &result {
            Ok(()) => ("completada", format!("{} descargados", megabytes(total))),
            Err(e) if e == super::download::CANCELLED => {
                ("cancelada", "Cancelada por el usuario".to_string())
            }
            Err(e) => ("error", e.clone()),
        };
        let _ = self.log_download(outcome, detail);
        result
    }

    /// No-op when nothing is downloading.
    pub fn cancel_download(&self) {
        if let Some(t) = self
            .download
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            t.cancel();
        }
    }

    pub fn delete_model(&self) -> Result<(), String> {
        self.engine.delete_model()
    }

    /// `audio_b64`: a 16-bit PCM WAV (up to 4 MB) in base64. The audio goes to the local
    /// worker only; the text is returned to the UI for review, never sent anywhere.
    pub async fn transcribe(&self, audio_b64: &str) -> Result<String, String> {
        let bytes = validate_audio_b64(audio_b64)?;
        let pcm = wav_to_pcm16k(&bytes)?;
        let (_slot, cancel) =
            Slot::take(&self.transcription, "Ya hay una transcripción en curso.")?;
        self.engine.transcribe(pcm, cancel).await
    }

    /// Stop button / shortcut / window close: kills the transcription worker (S12).
    pub fn stop(&self) {
        if let Some(t) = self
            .transcription
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            t.cancel();
        }
    }
}

pub type SharedVoice = Arc<VoiceService>;
