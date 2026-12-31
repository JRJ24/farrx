use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::json;

use super::service::*;
use super::tests::*;
use super::*;
use crate::storage::{open_memory, AuditRepo};

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn service(engine: VoiceEngine) -> (Arc<VoiceService>, AuditRepo) {
    let audit = AuditRepo::new(open_memory().unwrap());
    (Arc::new(VoiceService::new(engine, audit.clone())), audit)
}

fn one_second_wav() -> String {
    b64(&wav_bytes(&sine(16_000, 1.0, 440.0), 1, 16_000))
}

// ---------- status mapping ----------

#[tokio::test]
async fn status_maps_not_installed_ready_and_error() {
    let dir = scratch("status");
    let content = b"modelo".to_vec();
    let file = model_file("config.json", &content);
    let (url, _) = serve(
        HashMap::from([("/config.json".to_string(), content.clone())]),
        vec![],
    )
    .await;
    let (exe, args) = (std::path::PathBuf::from("node"), vec![]);
    let engine = VoiceEngine::with_source(dir.clone(), exe, args, url, vec![file]);
    let (svc, _) = service(engine);

    let s = svc.status().await;
    assert_eq!(s.model, ModelView::NotInstalled);
    assert_eq!(s.size_to_download_bytes, 6);
    assert_eq!(
        serde_json::to_value(&s).unwrap(),
        json!({"model": {"state": "not_installed"}, "sizeToDownloadBytes": 6})
    );

    svc.download(|_| {}).await.unwrap();
    let s = svc.status().await;
    assert_eq!(s.model, ModelView::Ready { size_bytes: 6 });
    assert_eq!(s.size_to_download_bytes, 0);
    assert_eq!(
        serde_json::to_value(&s).unwrap(),
        json!({"model": {"state": "ready", "sizeBytes": 6}, "sizeToDownloadBytes": 0})
    );

    svc.delete_model().unwrap();
    assert_eq!(svc.status().await.model, ModelView::NotInstalled);
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn status_reports_a_failed_download_as_error_and_downloading_json_shape() {
    let dir = scratch("status-err");
    let file = model_file("config.json", b"modelo");
    let (url, _) = serve(HashMap::new(), vec![]).await; // 404
    let engine = VoiceEngine::with_source(dir.clone(), "node".into(), vec![], url, vec![file]);
    let (svc, _) = service(engine);
    assert!(svc.download(|_| {}).await.is_err());
    let s = svc.status().await;
    assert!(matches!(&s.model, ModelView::Error { message } if !message.is_empty()));
    assert_eq!(s.size_to_download_bytes, 6);
    assert_eq!(
        serde_json::to_value(ModelView::Downloading {
            received: 1,
            total: 9
        })
        .unwrap(),
        json!({"state": "downloading", "received": 1, "total": 9})
    );
    let _ = std::fs::remove_dir_all(dir);
}

// ---------- download: progress, audit, cancel ----------

#[tokio::test]
async fn download_emits_progress_and_is_logged_with_size_and_source() {
    let dir = scratch("dl");
    let a = vec![1u8; 300_000];
    let b = vec![2u8; 200_000];
    let files = vec![model_file("a.bin", &a), model_file("b.bin", &b)];
    let (url, _) = serve(
        HashMap::from([("/a.bin".to_string(), a), ("/b.bin".to_string(), b)]),
        vec![],
    )
    .await;
    let engine = VoiceEngine::with_source(dir.clone(), "node".into(), vec![], url.clone(), files);
    let (svc, audit) = service(engine);
    let events = Arc::new(Mutex::new(Vec::new()));
    let ev = events.clone();
    svc.download(move |p| ev.lock().unwrap().push(p))
        .await
        .unwrap();

    let events = events.lock().unwrap();
    assert!(!events.is_empty());
    assert!(events.windows(2).all(|w| w[0].received <= w[1].received));
    assert!(events.iter().all(|p| p.total == 500_000));
    assert_eq!(
        *events.last().unwrap(),
        VoiceProgress {
            received: 500_000,
            total: 500_000
        }
    );

    let log = audit.list(10, 0).unwrap();
    assert_eq!(log.len(), 2, "{log:?}");
    for e in &log {
        assert_eq!(e.kind, "voice");
        assert_eq!(e.action, "Descarga del modelo de voz");
        assert_eq!(e.target.as_deref(), Some(url.as_str()));
    }
    let outcomes: Vec<_> = log.iter().map(|e| e.outcome.clone().unwrap()).collect();
    assert!(outcomes.contains(&"iniciada".to_string()));
    assert!(outcomes.contains(&"completada".to_string()));
    assert!(log.iter().any(|e| e
        .detail
        .as_deref()
        .is_some_and(|d| d.contains("500000 bytes"))));
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn cancel_download_stops_it_cleans_up_and_is_logged() {
    let dir = scratch("dl-cancel");
    let a = vec![1u8; 400_000];
    let file = model_file("a.bin", &a);
    let (url, _) = serve(
        HashMap::from([("/a.bin".to_string(), a)]),
        vec!["/a.bin".to_string()],
    )
    .await;
    let engine = VoiceEngine::with_source(dir.clone(), "node".into(), vec![], url, vec![file]);
    let (svc, audit) = service(engine);
    let s2 = svc.clone();
    let task = tokio::spawn(async move { s2.download(|_| {}).await });
    // Wait until the download is in flight, then cancel.
    let t = Instant::now();
    while !matches!(svc.status().await.model, ModelView::Downloading { .. }) {
        assert!(t.elapsed() < Duration::from_secs(5));
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    svc.cancel_download();
    let err = task.await.unwrap().unwrap_err();
    assert!(err.to_lowercase().contains("cancel"), "{err}");
    assert_eq!(svc.status().await.model, ModelView::NotInstalled);
    assert!(leftovers(&dir).is_empty(), "{:?}", leftovers(&dir));
    let outcomes: Vec<_> = audit
        .list(10, 0)
        .unwrap()
        .iter()
        .map(|e| e.outcome.clone().unwrap())
        .collect();
    assert!(outcomes.contains(&"cancelada".to_string()), "{outcomes:?}");
    // Nothing downloading: cancelling is a harmless no-op.
    svc.cancel_download();
    let _ = std::fs::remove_dir_all(dir);
}

// ---------- transcribe: validation, stop ----------

#[tokio::test]
async fn transcribe_rejects_bad_audio_with_spanish_errors() {
    let dir = scratch("tr-val");
    let (svc, _) = service(engine_with(&dir, "http://127.0.0.1:9", vec![]));
    assert_eq!(
        svc.transcribe("").await.unwrap_err(),
        "No se detectó audio para transcribir."
    );
    assert_eq!(
        svc.transcribe("!!!no-base64!!!").await.unwrap_err(),
        "El audio no es válido."
    );
    assert_eq!(
        svc.transcribe(&b64(b"esto no es un wav"))
            .await
            .unwrap_err(),
        wav_to_pcm16k(b"esto no es un wav").unwrap_err()
    );
    let big = b64(&vec![0u8; 4 * 1024 * 1024 + 1]);
    assert_eq!(
        svc.transcribe(&big).await.unwrap_err(),
        "El audio es demasiado grande (máximo 4 MB)."
    );
    // Valid audio but no model installed.
    assert_eq!(
        svc.transcribe(&one_second_wav()).await.unwrap_err(),
        "El modelo de voz no está instalado."
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn transcribe_returns_the_worker_text_and_refuses_a_second_one_in_flight() {
    let dir = scratch("tr-ok");
    let worker = ps_worker(
        &dir,
        "[Console]::OpenStandardInput().CopyTo([IO.Stream]::Null); Start-Sleep -Seconds 2; '{\"text\":\" hola mundo \"}'",
    );
    let engine = ready_engine(&dir, worker).await;
    let (svc, _) = service(engine);
    let s2 = svc.clone();
    let first = tokio::spawn(async move { s2.transcribe(&one_second_wav()).await });
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(
        svc.transcribe(&one_second_wav()).await.unwrap_err(),
        "Ya hay una transcripción en curso."
    );
    assert_eq!(first.await.unwrap().unwrap(), "hola mundo");
    // The slot is free again.
    assert!(svc.transcribe(&one_second_wav()).await.is_ok());
    let _ = std::fs::remove_dir_all(dir);
}

#[tokio::test]
async fn stop_cancels_an_in_flight_transcription_and_kills_the_worker() {
    let dir = scratch("tr-stop");
    let pidfile = dir.join("pid.txt");
    let worker = ps_worker(
        &dir,
        &format!(
            "$PID | Out-File -Encoding ascii '{}'; Start-Sleep -Seconds 60",
            pidfile.display()
        ),
    );
    let engine = ready_engine(&dir, worker).await;
    let (svc, _) = service(engine);
    let s2 = svc.clone();
    let task = tokio::spawn(async move { s2.transcribe(&one_second_wav()).await });
    let t = Instant::now();
    while !pidfile.exists() {
        assert!(
            t.elapsed() < Duration::from_secs(15),
            "el worker no arrancó"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let stopped = Instant::now();
    svc.stop();
    let err = task.await.unwrap().unwrap_err();
    assert_eq!(err, "Transcripción cancelada.");
    assert!(stopped.elapsed() < Duration::from_secs(5));
    let pid: u32 = std::fs::read_to_string(&pidfile)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!pid_alive(pid), "el proceso {pid} sigue vivo");
    // Stop with nothing running is a no-op.
    svc.stop();
    let _ = std::fs::remove_dir_all(dir);
}

// ---------- worker resolution ----------

#[test]
fn worker_resolution_prefers_resources_then_env_then_repo() {
    let res = scratch("res");
    let repo = std::path::PathBuf::from("repo/voice/whisper.mjs");
    // No bundled worker: the env override, then the repo.
    assert_eq!(
        resolve_worker(Some("X:\\w.mjs".into()), Some(&res), repo.clone()),
        std::path::PathBuf::from("X:\\w.mjs")
    );
    assert_eq!(
        resolve_worker(Some("  ".into()), Some(&res), repo.clone()),
        repo
    );
    assert_eq!(resolve_worker(None, Some(&res), repo.clone()), repo);
    std::fs::create_dir_all(res.join("voice")).unwrap();
    std::fs::write(res.join("voice").join("whisper.mjs"), "").unwrap();
    assert_eq!(
        resolve_worker(None, Some(&res), repo.clone()),
        res.join("voice").join("whisper.mjs")
    );
    // A bundled worker wins over the env override.
    assert_eq!(
        resolve_worker(Some("X:\\w.mjs".into()), Some(&res), repo.clone()),
        res.join("voice").join("whisper.mjs")
    );
    let _ = std::fs::remove_dir_all(res);
}
