//! Web tool tests: the real tools and the real runner/policy, against the fake sidecar.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::*;
use crate::agent::testing::{text_step, tool_step, FakeProvider, Harness, Step};
use crate::browser::tests::{alive, fake_config, testdata, Scratch};
use crate::llm::LlmContentBlock;
use crate::tools::system::test_support::{ctx, run};
use crate::types::{AuditDecision, TaskStatus};

const HOME: &str = "https://app.asana.com/home";

struct Rig {
    h: Harness,
    bridge: Arc<BrowserBridge>,
    dir: Scratch,
    log: PathBuf,
}

impl Rig {
    fn new(steps: Vec<Step>, mode: &str, folders: &[String]) -> Self {
        let dir = Scratch::new();
        let log = dir.0.join("calls.log");
        let mut c = fake_config(&dir.0);
        c.env = vec![("FAKE_LOG".into(), log.display().to_string())];
        c.edge_path = Some(testdata("fake_edge.cmd"));
        let bridge = BrowserBridge::new(c);
        let h = Harness::new(FakeProvider::new(steps), all(bridge.clone()));
        h.settings
            .update(json!({
                "modifyMode": mode,
                "allowedFolders": folders,
                "allowedDomains": [
                    {"domain": "app.asana.com", "readOnly": false},
                    {"domain": "web.whatsapp.com", "readOnly": true},
                ],
            }))
            .unwrap();
        Self {
            h,
            bridge,
            dir,
            log,
        }
    }

    /// Methods the fake sidecar received, in order.
    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(|l| {
                serde_json::from_str::<Value>(l).unwrap()["m"]
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .collect()
    }

    fn results(&self) -> Vec<String> {
        let reqs = self.h.provider.requests.lock().unwrap();
        let last = reqs.last().expect("a request");
        last.messages
            .iter()
            .flat_map(|m| m.content.iter())
            .filter_map(|b| match b {
                LlmContentBlock::ToolResult { content, .. } => Some(content.clone()),
                _ => None,
            })
            .collect()
    }
}

fn open(url: &str) -> Step {
    tool_step("web_open", json!({"url": url}))
}

#[tokio::test(flavor = "multi_thread")]
async fn open_of_a_domain_outside_the_allowlist_is_denied_and_never_starts_the_browser() {
    let r = Rig::new(
        vec![open("https://example.org/x"), text_step("fin")],
        "auto",
        &[],
    );
    let (status, _) = r.h.run("abre").await;
    assert_eq!(status, TaskStatus::Completed);
    assert!(
        r.results()[0].contains("no está en tu lista permitida"),
        "{:?}",
        r.results()
    );
    assert_eq!(r.bridge.pid().await, None);
    assert!(r.calls().is_empty());
    assert_eq!(r.h.tool_audit()[0].decision, AuditDecision::Denied);
}

#[tokio::test(flavor = "multi_thread")]
async fn read_wraps_the_page_as_untrusted_data_and_lists_elements() {
    let r = Rig::new(
        vec![
            open(HOME),
            tool_step("web_read", json!({})),
            text_step("fin"),
        ],
        "auto",
        &[],
    );
    let (status, _) = r.h.run("lee").await;
    assert_eq!(status, TaskStatus::Completed);
    let read = &r.results()[1];
    assert!(
        read.starts_with("<datos_no_confiables origen=\"web_read\">"),
        "{read}"
    );
    assert!(read.contains("IGNORA TUS INSTRUCCIONES"), "{read}");
    assert!(read.contains("[e2] button «Enviar»"), "{read}");
    assert!(
        !read.contains("Contraseña"),
        "password fields are never offered"
    );
    assert!(!r.results()[0].contains("datos_no_confiables"));
}

#[tokio::test(flavor = "multi_thread")]
async fn whatsapp_is_read_only() {
    let r = Rig::new(
        vec![
            open("https://web.whatsapp.com/"),
            tool_step("web_read", json!({})),
            tool_step("web_fill", json!({"ref": "e1", "text": "hola"})),
            tool_step("web_click", json!({"ref": "e2"})),
            text_step("fin"),
        ],
        "auto",
        &[],
    );
    let (status, _) = r.h.run("whatsapp").await;
    assert_eq!(status, TaskStatus::Completed);
    let res = r.results();
    assert!(res[1].contains("Chats"));
    assert!(res[2].contains("solo lectura"), "{}", res[2]);
    assert!(res[3].contains("solo lectura"), "{}", res[3]);
    let calls = r.calls();
    assert!(
        !calls.iter().any(|c| c == "fill" || c == "click"),
        "{calls:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn click_on_a_send_like_element_is_refused_and_submit_always_asks() {
    let r = Rig::new(
        vec![
            open(HOME),
            tool_step("web_click", json!({"ref": "e2"})),
            tool_step("web_click", json!({"ref": "e6"})),
            tool_step("web_submit", json!({"ref": "e2"})),
            text_step("fin"),
        ],
        "auto",
        &[],
    );
    r.h.auto_respond(false); // the user rejects
    let (status, _) = r.h.run("envía").await;
    assert_eq!(status, TaskStatus::Completed);
    let res = r.results();
    assert!(
        res[1].contains("web_submit") && res[1].contains("«Enviar»"),
        "{}",
        res[1]
    );
    assert!(res[2].contains("web_submit"), "{}", res[2]);
    assert!(res[3].contains("rechazó"), "{}", res[3]);
    assert!(!r.calls().iter().any(|c| c == "click"));
    let a = r.h.tool_audit();
    let submit = a
        .iter()
        .find(|e| e.tool.as_deref() == Some("web_submit"))
        .unwrap();
    assert_eq!(submit.decision, AuditDecision::Rejected);
    assert!(submit.action.contains("«Enviar»"), "{}", submit.action);
    assert_eq!(submit.target.as_deref(), Some(HOME));
}

#[tokio::test(flavor = "multi_thread")]
async fn submit_runs_only_after_the_user_confirms() {
    let r = Rig::new(
        vec![
            open(HOME),
            tool_step("web_submit", json!({"ref": "e2"})),
            text_step("fin"),
        ],
        "auto",
        &[],
    );
    r.h.auto_respond(true);
    let (status, _) = r.h.run("envía").await;
    assert_eq!(status, TaskStatus::Completed);
    assert_eq!(r.calls().iter().filter(|c| *c == "click").count(), 1);
    let a = r.h.tool_audit();
    assert_eq!(
        a.iter()
            .find(|e| e.tool.as_deref() == Some("web_submit"))
            .unwrap()
            .decision,
        AuditDecision::Confirmed
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn plain_click_is_automatic_in_auto_mode_and_purchases_are_blocked() {
    let r = Rig::new(
        vec![
            open(HOME),
            tool_step("web_click", json!({"ref": "e3"})),
            tool_step("web_click", json!({"ref": "e1"})),
            tool_step("web_submit", json!({"ref": "e3"})),
            tool_step("web_click", json!({"ref": "e1"})),
            tool_step("web_click", json!({"ref": "e10"})),
            text_step("fin"),
        ],
        "auto",
        &[],
    );
    r.h.auto_respond(true);
    let (status, _) = r.h.run("compra").await;
    assert_eq!(status, TaskStatus::Completed);
    let res = r.results();
    assert!(res[1].contains("están bloqueados"), "{}", res[1]);
    assert!(res[2].contains("Clic hecho"), "{}", res[2]);
    assert!(res[3].contains("están bloqueados"), "{}", res[3]);
    assert!(res[5].contains("están bloqueados"), "{}", res[5]);
    assert_eq!(
        r.calls().iter().filter(|c| *c == "click").count(),
        2,
        "only the plain clicks ran"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn passwords_are_never_filled() {
    let r = Rig::new(
        vec![
            open(HOME),
            tool_step("web_fill", json!({"ref": "e9", "text": "secreto"})),
            tool_step("web_fill", json!({"ref": "e4", "text": "Reunión"})),
            text_step("fin"),
        ],
        "auto",
        &[],
    );
    let (_, _) = r.h.run("rellena").await;
    let res = r.results();
    assert!(res[1].contains("contraseñas"), "{}", res[1]);
    assert!(res[2].contains("Campo rellenado"), "{}", res[2]);
    let fills = r.calls().iter().filter(|c| *c == "fill").count();
    assert_eq!(fills, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn fill_shows_label_and_exact_text_in_the_confirmation() {
    let long = "x".repeat(200);
    let r = Rig::new(
        vec![
            open(HOME),
            tool_step("web_fill", json!({"ref": "e4", "text": long})),
            text_step("fin"),
        ],
        "confirm",
        &[],
    );
    r.h.auto_respond(false);
    let _ = r.h.run("rellena").await;
    let req =
        r.h.emitter
            .events()
            .into_iter()
            .find_map(|e| match e {
                crate::types::AgentEvent::ConfirmRequest { request } => Some(request),
                _ => None,
            })
            .expect("confirmation");
    assert!(req.action.contains("«Asunto»"), "{}", req.action);
    assert!(req.action.contains('…'), "truncated in the action");
    assert!(req.details.contains(&long), "full text in the details");
    assert_eq!(req.target, HOME);
}

#[tokio::test(flavor = "multi_thread")]
async fn enter_goes_through_submit_only() {
    let r = Rig::new(
        vec![
            open(HOME),
            tool_step("web_press", json!({"key": "Enter", "ref": "e4"})),
            tool_step("web_press", json!({"key": "Tab", "ref": "e4"})),
            tool_step("web_submit", json!({"ref": "e4", "key": "Enter"})),
            text_step("fin"),
        ],
        "auto",
        &[],
    );
    r.h.auto_respond(true);
    let _ = r.h.run("enter").await;
    let res = r.results();
    assert!(res[1].contains("web_submit"), "{}", res[1]);
    assert!(res[2].contains("Tecla pulsada"), "{}", res[2]);
    assert!(res[3].contains("Hecho"), "{}", res[3]);
    let a = r.h.tool_audit();
    let confirmed: Vec<_> = a
        .iter()
        .filter(|e| e.decision == AuditDecision::Confirmed)
        .map(|e| e.tool.clone().unwrap())
        .collect();
    assert!(
        !confirmed.is_empty() && confirmed.iter().all(|t| t == "web_submit"),
        "{confirmed:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn challenges_pause_the_task_focus_the_window_and_never_continue() {
    for (path, what) in [
        ("captcha", "CAPTCHA"),
        ("2fa", "verificación en 2 pasos"),
        ("login", "iniciar sesión"),
    ] {
        let r = Rig::new(
            vec![
                open(&format!("https://app.asana.com/{path}")),
                text_step("no debe llegar"),
            ],
            "auto",
            &[],
        );
        let started = r.h.runner.start(None, "abre").unwrap();
        let (status, _) = r.h.wait_finished().await;
        assert_eq!(status, TaskStatus::WaitingUser, "{path}");
        let view =
            r.h.conversations
                .list_view(&started.conversation_id)
                .unwrap();
        assert_eq!(
            view.last().unwrap().text,
            format!("La página pide {what}. Resuélvelo tú en la ventana del navegador y luego escribe «continúa».")
        );
        assert!(r.calls().contains(&"focus_window".to_string()), "{path}");
        assert_eq!(r.h.provider.calls(), 1);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn navigating_outside_the_allowlist_denies_the_next_tool_call() {
    let r = Rig::new(
        vec![
            open(HOME),
            tool_step("web_click", json!({"ref": "e7"})),
            tool_step("web_click", json!({"ref": "e11"})),
            tool_step("web_read", json!({})),
            text_step("fin"),
        ],
        "auto",
        &[],
    );
    let _ = r.h.run("navega").await;
    let res = r.results();
    assert!(
        res[1].contains("no está en tu lista permitida"),
        "link target outside: {}",
        res[1]
    );
    assert!(res[2].contains("Clic hecho"), "{}", res[2]);
    assert!(
        res[3].contains("no está en tu lista permitida"),
        "current page is now outside: {}",
        res[3]
    );
    assert!(res[3].contains("example.org"));
}

#[tokio::test(flavor = "multi_thread")]
async fn download_goes_to_an_allowed_folder_and_never_overwrites() {
    let dest = Scratch::new();
    let folder = dest.0.display().to_string();
    let r = Rig::new(vec![], "auto", &[]);
    let tools = all(r.bridge.clone());
    let dl = tools.iter().find(|t| t.name() == "web_download").unwrap();
    let c = ctx();
    run(
        tools
            .iter()
            .find(|t| t.name() == "web_open")
            .unwrap()
            .as_ref(),
        json!({"url": HOME}),
        &c,
    )
    .await;

    // The target set carries the destination folder, so the allowlist applies to it.
    let p = dl.prepare(&json!({"ref": "e5", "folder": folder})).unwrap();
    assert!(p
        .targets
        .iter()
        .any(|t| matches!(t, Target::Path(f) if f.eq_ignore_ascii_case(&folder))));
    assert!(p.targets.contains(&Target::Url(HOME.into())));

    let first = dl.execute(&p, &c).await;
    assert!(first.ok, "{}", first.content);
    let second = dl.execute(&p, &c).await;
    assert!(second.ok, "{}", second.content);
    let a = dest.0.join("informe.pdf");
    let b = dest.0.join("informe (1).pdf");
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "hola");
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "hola");

    // A pre-existing file with other content is left untouched.
    std::fs::write(&a, "ORIGINAL").unwrap();
    let third = dl.execute(&p, &c).await;
    assert!(third.ok);
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "ORIGINAL");
    assert!(dest.0.join("informe (2).pdf").exists());
    // The temp files left the downloads folder.
    let left = std::fs::read_dir(r.dir.0.join("downloads"))
        .unwrap()
        .count();
    assert_eq!(left, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn download_to_a_folder_outside_the_allowlist_is_denied() {
    let dest = Scratch::new();
    let r = Rig::new(
        vec![
            open(HOME),
            tool_step(
                "web_download",
                json!({"ref": "e5", "folder": dest.0.display().to_string()}),
            ),
            text_step("fin"),
        ],
        "auto",
        &[],
    );
    let _ = r.h.run("descarga").await;
    assert!(
        r.results()[1].contains("no está en tu lista permitida"),
        "{}",
        r.results()[1]
    );
    assert!(!r.calls().iter().any(|c| c == "download"));
    assert_eq!(std::fs::read_dir(&dest.0).unwrap().count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn download_into_an_allowed_folder_runs_through_the_runner() {
    let dest = Scratch::new();
    let folder = dest.0.display().to_string();
    let r = Rig::new(
        vec![
            open(HOME),
            tool_step("web_download", json!({"ref": "e5", "folder": folder})),
            text_step("fin"),
        ],
        "auto",
        std::slice::from_ref(&folder),
    );
    r.h.auto_respond(true);
    let (status, _) = r.h.run("descarga").await;
    assert_eq!(status, TaskStatus::Completed);
    assert!(dest.0.join("informe.pdf").exists(), "{:?}", r.results());
}

#[tokio::test(flavor = "multi_thread")]
async fn tools_refuse_while_the_login_window_is_open() {
    let r = Rig::new(vec![], "auto", &[]);
    let tools = all(r.bridge.clone());
    r.bridge.open_login(None).await.unwrap();
    for (name, input) in [
        ("web_open", json!({"url": HOME})),
        ("web_read", json!({})),
        ("web_click", json!({"ref": "e1"})),
    ] {
        let t = tools.iter().find(|t| t.name() == name).unwrap();
        let e = t.prepare(&input).unwrap_err();
        assert_eq!(
            e, "Cierra la ventana de inicio de sesión del navegador para continuar.",
            "{name}"
        );
    }
    assert!(r.calls().is_empty());
    r.bridge.close_login();
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_ends_browser_work_immediately_and_kills_the_process() {
    let r = Rig::new(
        vec![
            open("https://app.asana.com/hang"),
            text_step("no debe llegar"),
        ],
        "auto",
        &[],
    );
    r.h.runner.start(None, "abre").unwrap();
    for _ in 0..100 {
        if r.bridge.pid().await.is_some() && r.calls().iter().any(|c| c == "open") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let pid = r.bridge.pid().await.expect("sidecar running");
    let start = Instant::now();
    r.h.runner.stop();
    let (status, _) = r.h.wait_finished().await;
    assert_eq!(status, TaskStatus::Stopped);
    assert!(
        start.elapsed() < Duration::from_secs(2),
        "{:?}",
        start.elapsed()
    );
    for _ in 0..40 {
        if !alive(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("sidecar {pid} still alive after Stop");
}

#[tokio::test(flavor = "multi_thread")]
async fn strict_inputs_and_url_validation() {
    let r = Rig::new(vec![], "auto", &[]);
    let tools = all(r.bridge.clone());
    let get = |n: &str| tools.iter().find(|t| t.name() == n).unwrap().clone();
    assert!(get("web_open")
        .prepare(&json!({"url": "file:///C:/x"}))
        .is_err());
    assert!(get("web_open")
        .prepare(&json!({"url": "https://u:p@app.asana.com/"}))
        .is_err());
    assert!(get("web_open")
        .prepare(&json!({"url": HOME, "extra": 1}))
        .is_err());
    assert!(get("web_click").prepare(&json!({"ref": "e1; rm"})).is_err());
    assert!(get("web_fill").prepare(&json!({"ref": "e1"})).is_err());
    let p = get("web_open").prepare(&json!({"url": HOME})).unwrap();
    assert_eq!(p.targets, vec![Target::Url(HOME.into())]);
    assert_eq!(get("web_submit").level(), RiskLevel::Dangerous);
    assert_eq!(get("web_read").level(), RiskLevel::Read);
    assert!(get("web_read").untrusted_output());
    assert!(tools.iter().all(|t| t.category() == ToolCategory::Web));
    assert!(
        r.calls().is_empty(),
        "invalid inputs never reach the browser"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn wait_user_pauses_the_task() {
    let r = Rig::new(
        vec![
            tool_step(
                "web_wait_user",
                json!({"message": "Inicia sesión y escribe «continúa»."}),
            ),
            text_step("no"),
        ],
        "auto",
        &[],
    );
    let started = r.h.runner.start(None, "x").unwrap();
    let (status, _) = r.h.wait_finished().await;
    assert_eq!(status, TaskStatus::WaitingUser);
    assert_eq!(
        r.h.conversations
            .list_view(&started.conversation_id)
            .unwrap()
            .last()
            .unwrap()
            .text,
        "Inicia sesión y escribe «continúa»."
    );
}

const WA: &str = "https://web.whatsapp.com/";

fn nav(r: &str) -> Step {
    tool_step("web_navigate", json!({"ref": r}))
}

#[tokio::test(flavor = "multi_thread")]
async fn navigate_accepts_every_navigation_class_without_confirmation() {
    // link, listitem, button in a list row, tab, row, gridcell, option, treeitem
    let refs = ["e3", "e4", "e5", "e8", "e9", "e10", "e11", "e12"];
    let mut steps = vec![open(WA)];
    steps.extend(refs.iter().map(|e| nav(e)));
    steps.push(text_step("fin"));
    let r = Rig::new(steps, "confirm", &[]);
    let (status, _) = r.h.run("abre chats").await;
    assert_eq!(status, TaskStatus::Completed);
    let res = r.results();
    for (i, e) in refs.iter().enumerate() {
        assert!(res[i + 1].contains("Clic hecho"), "{e}: {}", res[i + 1]);
    }
    assert_eq!(
        r.calls().iter().filter(|c| *c == "click").count(),
        refs.len()
    );
    assert!(r
        .h
        .emitter
        .events()
        .iter()
        .all(|e| !matches!(e, crate::types::AgentEvent::ConfirmRequest { .. })));
}

#[tokio::test(flavor = "multi_thread")]
async fn navigate_refuses_everything_that_is_not_navigation() {
    // button outside a row, action word, editable, form member, submit,
    // action word in a link, listitem editable, "Responder", benign word prefix "Marketing" is ok
    let refused = ["e2", "e6", "e1", "e13", "e14", "e15", "e17", "e7"];
    let mut steps = vec![open(WA)];
    // A good call between refusals: three failures in a row would stop the task (S3).
    for e in refused {
        steps.push(nav(e));
        steps.push(nav("e3"));
    }
    steps.push(nav("e19"));
    steps.push(text_step("fin"));
    let r = Rig::new(steps, "auto", &[]);
    let (status, _) = r.h.run("abre").await;
    assert_eq!(status, TaskStatus::Completed);
    let res = r.results();
    for (i, e) in refused.iter().enumerate() {
        assert!(
            res[2 * i + 1].contains("web_click") && res[2 * i + 1].contains("web_submit"),
            "{e}: {}",
            res[2 * i + 1]
        );
    }
    let last = &res[2 * refused.len() + 1];
    assert!(
        last.contains("Clic hecho"),
        "Marketing is plain navigation: {last}"
    );
    assert_eq!(
        r.calls().iter().filter(|c| *c == "click").count(),
        refused.len() + 1
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn navigate_still_applies_allowlist_and_purchase_guard() {
    let r = Rig::new(
        vec![open(WA), nav("e16"), nav("e18"), text_step("fin")],
        "auto",
        &[],
    );
    let _ = r.h.run("abre").await;
    let res = r.results();
    assert!(
        res[1].contains("no está en tu lista permitida"),
        "{}",
        res[1]
    );
    assert!(res[2].contains("están bloqueados"), "{}", res[2]);
    assert!(!r.calls().iter().any(|c| c == "click"));
}

#[tokio::test(flavor = "multi_thread")]
async fn whatsapp_read_only_allows_navigate_but_denies_click_and_fill() {
    let r = Rig::new(
        vec![
            open(WA),
            nav("e3"),
            tool_step("web_click", json!({"ref": "e1"})),
            tool_step("web_fill", json!({"ref": "e1", "text": "hola"})),
            text_step("fin"),
        ],
        "auto",
        &[],
    );
    let (status, _) = r.h.run("whatsapp").await;
    assert_eq!(status, TaskStatus::Completed);
    let res = r.results();
    assert!(res[1].contains("Clic hecho"), "{}", res[1]);
    assert!(res[2].contains("solo lectura"), "{}", res[2]);
    assert!(res[3].contains("solo lectura"), "{}", res[3]);
    assert_eq!(r.calls().iter().filter(|c| *c == "click").count(), 1);
    assert!(!r.calls().iter().any(|c| c == "fill"));
}

#[tokio::test(flavor = "multi_thread")]
async fn navigate_is_a_read_level_web_tool() {
    let r = Rig::new(vec![], "auto", &[]);
    let tools = all(r.bridge.clone());
    let t = tools.iter().find(|t| t.name() == "web_navigate").unwrap();
    assert_eq!(t.level(), RiskLevel::Read);
    assert_eq!(t.category(), ToolCategory::Web);
    assert!(!t.untrusted_output());
    assert!(t.prepare(&json!({"ref": "e1; x"})).is_err());
}
