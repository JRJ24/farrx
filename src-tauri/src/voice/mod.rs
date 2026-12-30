//! Local speech-to-text (S25): Whisper base, CPU only, audio never leaves the PC.
//!
//! Engine: a Node worker (`voice/whisper.mjs`, `@huggingface/transformers` 4.x on
//! onnxruntime-node, quantized `Xenova/whisper-base`) spawned per transcription and
//! killed on cancel/drop. The worker runs with remote models disabled: the only network
//! access of this module is the explicit [`VoiceEngine::download_model`] (model files,
//! not user data), from the pinned URL in [`manifest`] with a SHA-256 per file.
//!
//! # Engine API (wired in `service` and the `voice_*` commands)
//! - `VoiceEngine::new(models_dir, node_exe, worker_script)`; `node_exe` is `FARRX_NODE`/`node`
//!   (like the browser sidecar) and `worker_script` is `voice/whisper.mjs` (needs
//!   `npm --prefix voice install`; Phase 5 bundles both).
//! - `model_status().await -> ModelStatus` (`NotInstalled | Downloading{received,total} |
//!   Ready{size_bytes} | Error(String)`), cheap: checks file sizes only.
//! - `download_model(on_progress(received,total), cancel).await -> Result<(), String>`; call it
//!   only after explicit user consent. One download at a time; partial files are removed on
//!   error or cancel; installed files are skipped on retry.
//! - `transcribe(pcm_16k_mono_f32, cancel).await -> Result<String, String>`: Spanish forced,
//!   1 ..= 60 s, trimmed text. Cancel or dropping the future kills the worker process.
//! - `delete_model() -> Result<(), String>`.
//! - `wav_to_pcm16k(bytes) -> Result<Vec<f32>, String>`: 16-bit PCM WAV, mono/stereo, any rate.
//!
//! All errors are Spanish, user-facing strings. Model size on disk: ~80 MB (q8).

pub mod download;
pub mod manifest;
pub mod service;
pub mod wav;

#[cfg(test)]
mod service_tests;
#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

pub use manifest::ModelFile;
pub use wav::wav_to_pcm16k;

/// Longest audio accepted, in seconds.
pub const MAX_SECONDS: usize = 60;
pub const SAMPLE_RATE: usize = 16_000;
/// Hard ceiling for one transcription (model load + decoding on CPU).
const WORKER_TIMEOUT: Duration = Duration::from_secs(180);
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModelStatus {
    NotInstalled,
    Downloading { received: u64, total: u64 },
    Ready { size_bytes: u64 },
    Error(String),
}

#[derive(Default)]
struct State {
    downloading: Option<(u64, u64)>,
    last_error: Option<String>,
}

pub struct VoiceEngine {
    models_dir: PathBuf,
    worker_exe: PathBuf,
    worker_args: Vec<OsString>,
    base_url: String,
    files: Vec<ModelFile>,
    state: Arc<Mutex<State>>,
}

#[derive(Deserialize)]
struct WorkerReply {
    text: Option<String>,
    error: Option<String>,
}

impl VoiceEngine {
    /// `node_exe` runs `worker_script` (`voice/whisper.mjs`).
    pub fn new(models_dir: PathBuf, node_exe: PathBuf, worker_script: PathBuf) -> Self {
        Self::with_source(
            models_dir,
            node_exe,
            vec![worker_script.into_os_string()],
            manifest::BASE_URL.to_string(),
            manifest::default_files(),
        )
    }

    /// Full control over worker command and download source (tests and packaging).
    /// The models directory is appended as the last worker argument.
    pub fn with_source(
        models_dir: PathBuf,
        worker_exe: PathBuf,
        worker_args: Vec<OsString>,
        base_url: String,
        files: Vec<ModelFile>,
    ) -> Self {
        Self {
            models_dir,
            worker_exe,
            worker_args,
            base_url,
            files,
            state: Arc::default(),
        }
    }

    /// Bytes a full model download transfers.
    pub fn total_size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    /// Where the model files come from (for the action log).
    pub fn source_url(&self) -> &str {
        &self.base_url
    }

    fn model_root(&self) -> PathBuf {
        self.models_dir.join(manifest::MODEL_DIR)
    }

    pub async fn model_status(&self) -> ModelStatus {
        {
            let st = self.state.lock().unwrap();
            if let Some((received, total)) = st.downloading {
                return ModelStatus::Downloading { received, total };
            }
        }
        let root = self.model_root();
        let mut present = 0usize;
        for f in &self.files {
            if download::is_installed(&root, f).await {
                present += 1;
            }
        }
        if present == self.files.len() && !self.files.is_empty() {
            return ModelStatus::Ready {
                size_bytes: self.files.iter().map(|f| f.size).sum(),
            };
        }
        if let Some(e) = self.state.lock().unwrap().last_error.clone() {
            return ModelStatus::Error(e);
        }
        ModelStatus::NotInstalled
    }

    pub async fn download_model(
        &self,
        on_progress: impl Fn(u64, u64) + Send + Sync,
        cancel: CancellationToken,
    ) -> Result<(), String> {
        let total: u64 = self.files.iter().map(|f| f.size).sum();
        {
            let mut st = self.state.lock().unwrap();
            if st.downloading.is_some() {
                return Err("Ya hay una descarga del modelo en curso.".into());
            }
            st.downloading = Some((0, total));
            st.last_error = None;
        }
        let result = self.download_all(total, &on_progress, &cancel).await;
        let mut st = self.state.lock().unwrap();
        st.downloading = None;
        if let Err(e) = &result {
            // A cancellation is a user choice, not a model error.
            if e != download::CANCELLED {
                st.last_error = Some(e.clone());
            }
        }
        result
    }

    async fn download_all(
        &self,
        total: u64,
        on_progress: &(dyn Fn(u64, u64) + Send + Sync),
        cancel: &CancellationToken,
    ) -> Result<(), String> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(20))
            .read_timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| format!("No se pudo iniciar la descarga: {e}"))?;
        let root = self.model_root();
        let received = Arc::new(std::sync::atomic::AtomicU64::new(0));
        for file in &self.files {
            if cancel.is_cancelled() {
                return Err(download::CANCELLED.into());
            }
            if download::is_installed(&root, file).await {
                let r =
                    received.fetch_add(file.size, std::sync::atomic::Ordering::SeqCst) + file.size;
                self.set_progress(r, total);
                on_progress(r, total);
                continue;
            }
            let state = self.state.clone();
            let received_c = received.clone();
            let on_chunk = move |n: u64| {
                let r = received_c.fetch_add(n, std::sync::atomic::Ordering::SeqCst) + n;
                state.lock().unwrap().downloading = Some((r, total));
                on_progress(r, total);
            };
            let base = file_start(&received);
            let res =
                download::fetch_file(&client, &self.base_url, &root, file, &on_chunk, cancel).await;
            if res.is_err() {
                // Bytes of a failed file do not count.
                received.store(base, std::sync::atomic::Ordering::SeqCst);
            }
            res?;
        }
        Ok(())
    }

    fn set_progress(&self, received: u64, total: u64) {
        self.state.lock().unwrap().downloading = Some((received, total));
    }

    pub async fn transcribe(
        &self,
        pcm_16k_mono_f32: Vec<f32>,
        cancel: CancellationToken,
    ) -> Result<String, String> {
        if pcm_16k_mono_f32.is_empty() {
            return Err("No se detectó audio para transcribir.".into());
        }
        if pcm_16k_mono_f32.len() > MAX_SECONDS * SAMPLE_RATE {
            return Err(format!(
                "El audio es demasiado largo: el máximo es {MAX_SECONDS} segundos."
            ));
        }
        if !matches!(self.model_status().await, ModelStatus::Ready { .. }) {
            return Err("El modelo de voz no está instalado.".into());
        }
        let mut cmd = tokio::process::Command::new(&self.worker_exe);
        cmd.args(&self.worker_args)
            .arg(&self.models_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        let mut child = cmd
            .spawn()
            .map_err(|e| format!("No se pudo iniciar el motor de voz (¿falta Node?): {e}"))?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or("No se pudo iniciar el motor de voz.")?;
        let mut bytes = Vec::with_capacity(pcm_16k_mono_f32.len() * 4);
        for s in &pcm_16k_mono_f32 {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        let writer = tokio::spawn(async move {
            let _ = stdin.write_all(&bytes).await;
            let _ = stdin.shutdown().await;
        });
        let mut stdout = child
            .stdout
            .take()
            .ok_or("No se pudo iniciar el motor de voz.")?;
        enum Outcome {
            Done(Vec<u8>),
            Cancelled,
            TimedOut,
        }
        let outcome = {
            let collect = async {
                let mut buf = Vec::new();
                let _ = stdout.read_to_end(&mut buf).await;
                let _ = child.wait().await;
                buf
            };
            tokio::select! {
                _ = cancel.cancelled() => Outcome::Cancelled,
                _ = tokio::time::sleep(WORKER_TIMEOUT) => Outcome::TimedOut,
                buf = collect => Outcome::Done(buf),
            }
        };
        let stdout_bytes = match outcome {
            Outcome::Done(b) => b,
            Outcome::Cancelled | Outcome::TimedOut => {
                writer.abort();
                let _ = child.kill().await;
                return Err(match outcome {
                    Outcome::Cancelled => "Transcripción cancelada.".into(),
                    _ => "La transcripción tardó demasiado y se detuvo.".into(),
                });
            }
        };
        let line = String::from_utf8_lossy(&stdout_bytes);
        let reply: WorkerReply = line
            .lines()
            .rev()
            .find_map(|l| serde_json::from_str(l.trim()).ok())
            .ok_or("El motor de voz no devolvió un resultado.")?;
        match (reply.text, reply.error) {
            (Some(t), None) => Ok(t.trim().to_string()),
            (_, Some(e)) => Err(format!("Falló la transcripción: {e}")),
            _ => Err("El motor de voz no devolvió un resultado.".into()),
        }
    }

    pub fn delete_model(&self) -> Result<(), String> {
        if self.state.lock().unwrap().downloading.is_some() {
            return Err("No se puede borrar el modelo mientras se descarga.".into());
        }
        let root = self.model_root();
        if root.exists() {
            std::fs::remove_dir_all(&root)
                .map_err(|e| format!("No se pudo borrar el modelo: {e}"))?;
        }
        self.state.lock().unwrap().last_error = None;
        Ok(())
    }
}

fn file_start(received: &std::sync::atomic::AtomicU64) -> u64 {
    received.load(std::sync::atomic::Ordering::SeqCst)
}
