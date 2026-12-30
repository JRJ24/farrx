use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use super::wav::resample;
use super::*;

// ---------- helpers ----------

pub(super) fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("farrx-voice-{name}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

pub(super) fn wav_bytes(samples: &[i16], channels: u16, rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut b = Vec::new();
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_len).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&channels.to_le_bytes());
    b.extend_from_slice(&rate.to_le_bytes());
    b.extend_from_slice(&(rate * channels as u32 * 2).to_le_bytes());
    b.extend_from_slice(&(channels * 2).to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        b.extend_from_slice(&s.to_le_bytes());
    }
    b
}

pub(super) fn sine(rate: u32, secs: f32, hz: f32) -> Vec<i16> {
    (0..(rate as f32 * secs) as usize)
        .map(|i| ((i as f32 / rate as f32 * hz * std::f32::consts::TAU).sin() * 16000.0) as i16)
        .collect()
}

fn sha(b: &[u8]) -> String {
    Sha256::digest(b)
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

pub(super) fn model_file(path: &str, content: &[u8]) -> ModelFile {
    ModelFile {
        path: path.into(),
        size: content.len() as u64,
        sha256: sha(content),
    }
}

/// Minimal HTTP server. A body in `stall` is sent half and then the connection stays open.
pub(super) async fn serve(
    routes: HashMap<String, Vec<u8>>,
    stall: Vec<String>,
) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen_c = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let routes = routes.clone();
            let stall = stall.clone();
            let seen = seen_c.clone();
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                seen.lock().unwrap().push(path.clone());
                match routes.get(&path) {
                    Some(body) => {
                        let head = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        );
                        let _ = sock.write_all(head.as_bytes()).await;
                        if stall.contains(&path) {
                            let _ = sock.write_all(&body[..body.len() / 2]).await;
                            let _ = sock.flush().await;
                            tokio::time::sleep(Duration::from_secs(60)).await;
                        } else {
                            let _ = sock.write_all(body).await;
                        }
                    }
                    None => {
                        let _ = sock
                            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                            .await;
                    }
                }
            });
        }
    });
    (url, seen)
}

fn no_worker() -> (PathBuf, Vec<OsString>) {
    (PathBuf::from("node"), vec![])
}

pub(super) fn engine_with(dir: &Path, base: &str, files: Vec<ModelFile>) -> VoiceEngine {
    let (exe, args) = no_worker();
    VoiceEngine::with_source(dir.to_path_buf(), exe, args, base.to_string(), files)
}

pub(super) fn leftovers(dir: &Path) -> Vec<PathBuf> {
    fn walk(d: &Path, out: &mut Vec<PathBuf>) {
        if let Ok(rd) = std::fs::read_dir(d) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out)
                } else {
                    out.push(p)
                }
            }
        }
    }
    let mut v = Vec::new();
    walk(dir, &mut v);
    v
}

/// Fake worker: a PowerShell script standing in for `node whisper.mjs <models_dir>`.
pub(super) fn ps_worker(dir: &Path, body: &str) -> (PathBuf, Vec<OsString>) {
    let script = dir.join("fake.ps1");
    std::fs::write(&script, body).unwrap();
    (
        PathBuf::from("powershell.exe"),
        vec![
            "-NoProfile".into(),
            "-ExecutionPolicy".into(),
            "Bypass".into(),
            "-File".into(),
            script.into(),
        ],
    )
}

pub(super) async fn ready_engine(dir: &Path, worker: (PathBuf, Vec<OsString>)) -> VoiceEngine {
    let content = b"modelo".to_vec();
    let file = model_file("config.json", &content);
    let (url, _) = serve(
        HashMap::from([("/config.json".to_string(), content)]),
        vec![],
    )
    .await;
    let e = VoiceEngine::with_source(dir.to_path_buf(), worker.0, worker.1, url, vec![file]);
    e.download_model(|_, _| {}, CancellationToken::new())
        .await
        .unwrap();
    assert!(matches!(e.model_status().await, ModelStatus::Ready { .. }));
    e
}

// ---------- WAV ----------

#[test]
fn wav_mono_16k_is_passthrough_and_normalized() {
    let pcm = wav_to_pcm16k(&wav_bytes(&[0, 16384, -16384, -32768], 1, 16_000)).unwrap();
    assert_eq!(pcm, vec![0.0, 0.5, -0.5, -1.0]);
}

#[test]
fn wav_stereo_is_averaged_to_mono() {
    let pcm = wav_to_pcm16k(&wav_bytes(&[16384, -16384, 16384, 16384], 2, 16_000)).unwrap();
    assert_eq!(pcm, vec![0.0, 0.5]);
}

#[test]
fn wav_44100_resamples_to_16k_length_and_keeps_tone() {
    let pcm = wav_to_pcm16k(&wav_bytes(&sine(44_100, 1.0, 440.0), 1, 44_100)).unwrap();
    assert_eq!(pcm.len(), 16_000);
    let peak = pcm.iter().fold(0.0f32, |m, s| m.max(s.abs()));
    assert!((0.44..=0.5).contains(&peak), "peak {peak}");
    // 440 Hz => about 880 zero crossings per second.
    let zc = pcm
        .windows(2)
        .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
        .count();
    assert!((870..=890).contains(&zc), "crossings {zc}");
}

#[test]
fn wav_8k_upsamples_and_silence_stays_silent() {
    let pcm = wav_to_pcm16k(&wav_bytes(&vec![0i16; 8_000], 1, 8_000)).unwrap();
    assert_eq!(pcm.len(), 16_000);
    assert!(pcm.iter().all(|s| *s == 0.0));
    assert_eq!(resample(&[0.0, 1.0], 8_000, 16_000).len(), 4);
}

#[test]
fn wav_rejects_invalid_input_in_spanish() {
    assert_eq!(
        wav_to_pcm16k(b"no es wav").unwrap_err(),
        "El audio no es un archivo WAV válido."
    );
    let mut eight = wav_bytes(&[0, 0], 1, 16_000);
    eight[34] = 8;
    assert_eq!(
        wav_to_pcm16k(&eight).unwrap_err(),
        "Solo se admite WAV PCM de 16 bits."
    );
    let six = wav_bytes(&[0; 6], 6, 16_000);
    assert_eq!(
        wav_to_pcm16k(&six).unwrap_err(),
        "Solo se admite audio mono o estéreo."
    );
    let zero = wav_bytes(&[0, 0], 1, 0);
    assert!(wav_to_pcm16k(&zero).unwrap_err().contains("frecuencia"));
    let mut nodata = wav_bytes(&[], 1, 16_000);
    nodata.truncate(36);
    assert_eq!(
        wav_to_pcm16k(&nodata).unwrap_err(),
        "El audio WAV no contiene datos."
    );
}

#[test]
fn wav_tolerates_extra_chunks_and_oversized_data_length() {
    let mut b = wav_bytes(&[16384, 16384], 1, 16_000);
    // Insert a LIST chunk (odd length, padded) before "data".
    let mut list = b"LIST".to_vec();
    list.extend_from_slice(&3u32.to_le_bytes());
    list.extend_from_slice(&[1, 2, 3, 0]);
    b.splice(36..36, list);
    let data_at = b.windows(4).position(|w| w == b"data").unwrap();
    b[data_at + 4..data_at + 8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(wav_to_pcm16k(&b).unwrap(), vec![0.5, 0.5]);
}

// ---------- transcribe ----------

#[tokio::test]
async fn transcribe_rejects_empty_audio() {
    let e = engine_with(&scratch("empty"), "http://127.0.0.1:1", vec![]);
    let err = e
        .transcribe(vec![], CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(err, "No se detectó audio para transcribir.");
}

#[tokio::test]
async fn transcribe_rejects_more_than_60_seconds() {
    let e = engine_with(&scratch("long"), "http://127.0.0.1:1", vec![]);
    let err = e
        .transcribe(vec![0.0; 60 * 16_000 + 1], CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(
        err,
        "El audio es demasiado largo: el máximo es 60 segundos."
    );
}

#[tokio::test]
async fn transcribe_without_model_says_not_installed() {
    let e = engine_with(
        &scratch("nomodel"),
        "http://127.0.0.1:1",
        manifest::default_files(),
    );
    let err = e
        .transcribe(vec![0.0; 16_000], CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(err, "El modelo de voz no está instalado.");
}

#[tokio::test]
async fn transcribe_exactly_60_seconds_is_accepted_and_text_is_trimmed() {
    let dir = scratch("ok");
    let worker = ps_worker(
        &dir,
        "$n=0; $s=[Console]::OpenStandardInput(); $b=New-Object byte[] 65536; while(($r=$s.Read($b,0,$b.Length)) -gt 0){$n+=$r}; Write-Output ('{\"text\":\"  hola mundo  \",\"bytes\":'+$n+'}')",
    );
    let e = ready_engine(&dir, worker).await;
    let text = e
        .transcribe(vec![0.1; 60 * 16_000], CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(text, "hola mundo");
}

#[tokio::test]
async fn transcribe_reports_worker_error_in_spanish() {
    let dir = scratch("werr");
    let worker = ps_worker(&dir, "Write-Output '{\"error\":\"boom\"}'; exit 1");
    let e = ready_engine(&dir, worker).await;
    let err = e
        .transcribe(vec![0.1; 16_000], CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(err, "Falló la transcripción: boom");
}

#[tokio::test]
async fn transcribe_without_worker_output_is_an_error() {
    let dir = scratch("silent");
    let worker = ps_worker(&dir, "exit 3");
    let e = ready_engine(&dir, worker).await;
    let err = e
        .transcribe(vec![0.1; 16_000], CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(err, "El motor de voz no devolvió un resultado.");
}

pub(super) fn pid_alive(pid: u32) -> bool {
    let out = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/NH"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).contains(&pid.to_string())
}

#[tokio::test]
async fn transcribe_cancel_returns_quickly_and_kills_the_worker() {
    let dir = scratch("cancel");
    let pidfile = dir.join("pid.txt");
    let worker = ps_worker(
        &dir,
        &format!(
            "$PID | Out-File -Encoding ascii '{}'; Start-Sleep -Seconds 60",
            pidfile.display()
        ),
    );
    let e = ready_engine(&dir, worker).await;
    let cancel = CancellationToken::new();
    let c2 = cancel.clone();
    let canceller = tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(2500)).await;
        c2.cancel();
    });
    let started = Instant::now();
    let err = e.transcribe(vec![0.1; 16_000], cancel).await.unwrap_err();
    canceller.await.unwrap();
    assert_eq!(err, "Transcripción cancelada.");
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "tardó {:?}",
        started.elapsed()
    );
    let pid: u32 = std::fs::read_to_string(&pidfile)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!pid_alive(pid), "el proceso {pid} sigue vivo");
}

// ---------- download ----------

#[tokio::test]
async fn download_installs_verifies_and_reports_progress() {
    let dir = scratch("dl");
    let a = vec![7u8; 5000];
    let b = vec![9u8; 3000];
    let files = vec![model_file("a.json", &a), model_file("onnx/b.onnx", &b)];
    let (url, seen) = serve(
        HashMap::from([("/a.json".to_string(), a), ("/onnx/b.onnx".to_string(), b)]),
        vec![],
    )
    .await;
    let e = engine_with(&dir, &url, files);
    assert_eq!(e.model_status().await, ModelStatus::NotInstalled);
    let last = Arc::new(AtomicU64::new(0));
    let l2 = last.clone();
    e.download_model(
        move |r, t| {
            assert_eq!(t, 8000);
            assert!(r >= l2.swap(r, Ordering::SeqCst), "el progreso retrocedió");
        },
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(last.load(Ordering::SeqCst), 8000);
    assert_eq!(
        e.model_status().await,
        ModelStatus::Ready { size_bytes: 8000 }
    );
    assert!(dir.join("whisper-base/onnx/b.onnx").is_file());
    assert!(leftovers(&dir)
        .iter()
        .all(|p| p.extension().is_none_or(|x| x != "part")));
    // Retry skips installed files: no new requests.
    let before = seen.lock().unwrap().len();
    e.download_model(|_, _| {}, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(seen.lock().unwrap().len(), before);
}

#[tokio::test]
async fn download_sha_mismatch_errors_and_removes_partial() {
    let dir = scratch("sha");
    let good = vec![1u8; 4000];
    let mut file = model_file("m.onnx", &good);
    file.sha256 = sha(b"otro contenido");
    let (url, _) = serve(HashMap::from([("/m.onnx".to_string(), good)]), vec![]).await;
    let e = engine_with(&dir, &url, vec![file]);
    let err = e
        .download_model(|_, _| {}, CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(
        err,
        "La verificación SHA-256 de m.onnx falló: el archivo descargado no coincide."
    );
    assert!(
        leftovers(&dir).is_empty(),
        "quedaron archivos: {:?}",
        leftovers(&dir)
    );
    assert_eq!(e.model_status().await, ModelStatus::Error(err));
    // Deleting clears the error.
    e.delete_model().unwrap();
    assert_eq!(e.model_status().await, ModelStatus::NotInstalled);
}

#[tokio::test]
async fn download_http_error_and_size_mismatch_leave_nothing() {
    let dir = scratch("http");
    let body = vec![1u8; 100];
    let mut big = model_file("x.bin", &body);
    big.size = 50; // server sends more than expected
    let (url, _) = serve(HashMap::from([("/x.bin".to_string(), body)]), vec![]).await;
    let e = engine_with(&dir, &url, vec![big]);
    let err = e
        .download_model(|_, _| {}, CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(err, "El archivo x.bin es más grande de lo esperado.");
    assert!(leftovers(&dir).is_empty());

    let e = engine_with(&dir, &url, vec![model_file("falta.bin", b"zz")]);
    let err = e
        .download_model(|_, _| {}, CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(err, "La descarga del modelo falló (HTTP 404).");
    assert!(leftovers(&dir).is_empty());
}

#[tokio::test]
async fn download_cancel_removes_partial_and_is_not_a_model_error() {
    let dir = scratch("dlcancel");
    let body = vec![3u8; 200_000];
    let file = model_file("big.onnx", &body);
    let (url, _) = serve(
        HashMap::from([("/big.onnx".to_string(), body)]),
        vec!["/big.onnx".into()],
    )
    .await;
    let e = Arc::new(engine_with(&dir, &url, vec![file]));
    let cancel = CancellationToken::new();
    let (e2, c2) = (e.clone(), cancel.clone());
    let task = tokio::spawn(async move { e2.download_model(|_, _| {}, c2).await });
    // Wait until bytes started arriving (part file exists), then cancel.
    let started = Instant::now();
    while !leftovers(&dir)
        .iter()
        .any(|p| p.extension().is_some_and(|x| x == "part"))
    {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "la descarga no empezó"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(matches!(
        e.model_status().await,
        ModelStatus::Downloading { total: 200_000, .. }
    ));
    let t = Instant::now();
    cancel.cancel();
    let err = task.await.unwrap().unwrap_err();
    assert_eq!(err, "Descarga cancelada.");
    assert!(t.elapsed() < Duration::from_secs(3));
    assert!(
        leftovers(&dir).is_empty(),
        "quedaron archivos: {:?}",
        leftovers(&dir)
    );
    assert_eq!(e.model_status().await, ModelStatus::NotInstalled);
}

#[tokio::test]
async fn download_refuses_a_concurrent_second_download_and_delete_while_downloading() {
    let dir = scratch("conc");
    let body = vec![3u8; 1000];
    let file = model_file("big.onnx", &body);
    let (url, _) = serve(
        HashMap::from([("/big.onnx".to_string(), body)]),
        vec!["/big.onnx".into()],
    )
    .await;
    let e = Arc::new(engine_with(&dir, &url, vec![file]));
    let cancel = CancellationToken::new();
    let (e2, c2) = (e.clone(), cancel.clone());
    let task = tokio::spawn(async move { e2.download_model(|_, _| {}, c2).await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    let err = e
        .download_model(|_, _| {}, CancellationToken::new())
        .await
        .unwrap_err();
    assert_eq!(err, "Ya hay una descarga del modelo en curso.");
    assert_eq!(
        e.delete_model().unwrap_err(),
        "No se puede borrar el modelo mientras se descarga."
    );
    cancel.cancel();
    task.await.unwrap().unwrap_err();
}

#[tokio::test]
async fn delete_model_removes_files_and_is_idempotent() {
    let dir = scratch("del");
    let e = ready_engine(&dir, no_worker()).await;
    e.delete_model().unwrap();
    assert_eq!(e.model_status().await, ModelStatus::NotInstalled);
    assert!(!dir.join("whisper-base").exists());
    e.delete_model().unwrap();
}

#[test]
fn manifest_is_pinned_to_the_official_repo_with_sha_per_file() {
    assert!(manifest::BASE_URL.starts_with("https://huggingface.co/Xenova/whisper-base/resolve/"));
    let files = manifest::default_files();
    assert_eq!(files.len(), 7);
    for f in &files {
        assert_eq!(f.sha256.len(), 64, "{}", f.path);
        assert!(f.sha256.chars().all(|c| c.is_ascii_hexdigit()));
    }
    let total: u64 = files.iter().map(|f| f.size).sum();
    assert!((75_000_000..90_000_000).contains(&total));
}

// ---------- real model (manual) ----------

/// Proof of the real engine: downloads Whisper base (outside the repo) and transcribes a
/// Windows-TTS fixture. Run: `cargo test voice_real_model -- --ignored`.
#[tokio::test]
#[ignore = "descarga el modelo real (~80 MB) y necesita Node + `npm --prefix voice install`"]
async fn voice_real_model_transcribes_spanish_fixture() {
    let local = std::env::var("LOCALAPPDATA").expect("LOCALAPPDATA");
    let models = PathBuf::from(local).join("farrx-test-models");
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let script = manifest_dir.join("../voice/whisper.mjs");
    let e = VoiceEngine::new(models.clone(), PathBuf::from("node"), script);

    let t = Instant::now();
    e.download_model(
        |r, t| {
            if r % (8 << 20) < 70_000 {
                eprintln!("descarga {r}/{t}");
            }
        },
        CancellationToken::new(),
    )
    .await
    .unwrap();
    eprintln!("descarga/verificación: {:?}", t.elapsed());
    let status = e.model_status().await;
    eprintln!("estado: {status:?}");
    assert!(matches!(status, ModelStatus::Ready { .. }));

    let wav = std::fs::read(manifest_dir.join("src/voice/testdata/hola.wav")).unwrap();
    let pcm = wav_to_pcm16k(&wav).unwrap();
    eprintln!("audio: {:.1} s", pcm.len() as f32 / 16_000.0);
    let t = Instant::now();
    let text = e.transcribe(pcm, CancellationToken::new()).await.unwrap();
    eprintln!("transcripción ({:?}): {text}", t.elapsed());
    let lower = text.to_lowercase();
    // The fixture voice is en-US (no Spanish voice installed), so "hola" may come out as "ola".
    assert!(
        lower.contains("hola") || lower.contains("ola"),
        "texto: {text}"
    );
    for word in ["organiza", "carpeta", "descargas"] {
        assert!(lower.contains(word), "falta {word:?} en: {text}");
    }
}
