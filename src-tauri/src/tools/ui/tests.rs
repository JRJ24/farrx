use std::sync::Arc;

use serde_json::{json, Value};

use super::cache::{self, Meta};
use super::classify::PURCHASE_MESSAGE;
use super::winapi::FARRX_REFUSAL;
use super::PASSWORD_REFUSAL;
use crate::agent::testing::*;
use crate::policy::{evaluate_policy, Decision, PolicyRequest, ToolCategory};
use crate::storage::settings::default_settings;
use crate::tools::{Tool, ToolRegistry};
use crate::types::{ModifyMode, RiskLevel, Settings, TaskStatus};

fn registry() -> ToolRegistry {
    let mut r = ToolRegistry::new();
    super::register(&mut r).unwrap();
    r
}

fn tool(name: &str) -> Arc<dyn Tool> {
    registry()
        .get(name)
        .unwrap_or_else(|| panic!("falta {name}"))
}

/// A ref as `ui_inspect` would hand it out, without touching Windows.
fn make_ref(name: &str, control_type: &str, password: bool) -> String {
    cache::insert(
        Meta {
            app: "notepad.exe".into(),
            hwnd: 4242,
            window_title: "Sin título - Bloc de notas".into(),
            task_id: "t".into(),
            name: name.into(),
            control_type: control_type.into(),
            automation_id: String::new(),
            password,
        },
        None,
    )
}

fn settings(apps: &[&str], mode: ModifyMode) -> Settings {
    Settings {
        allowed_apps: apps.iter().map(|s| s.to_string()).collect(),
        modify_mode: mode,
        ..default_settings()
    }
}

fn decide(t: &dyn Tool, input: Value, s: &Settings) -> Decision {
    let p = t.prepare(&input).expect("prepare");
    evaluate_policy(&PolicyRequest {
        tool: t.name(),
        level: t.level(),
        category: t.category(),
        targets: &p.targets,
        tainted: false,
        settings: s,
        action_text: Some(&p.action),
    })
}

#[test]
fn registers_the_five_ui_tools_with_their_levels() {
    let r = registry();
    let specs: Vec<_> = r.specs().into_iter().map(|s| s.name).collect();
    assert_eq!(
        specs,
        [
            "ui_click",
            "ui_click_dangerous",
            "ui_inspect",
            "ui_select",
            "ui_type"
        ]
    );
    let expect = [
        ("ui_inspect", RiskLevel::Read, true),
        ("ui_click", RiskLevel::Modify, false),
        ("ui_click_dangerous", RiskLevel::Dangerous, false),
        ("ui_type", RiskLevel::Modify, false),
        ("ui_select", RiskLevel::Modify, false),
    ];
    for (name, level, untrusted) in expect {
        let t = r.get(name).unwrap();
        assert_eq!(t.level(), level, "{name}");
        assert_eq!(t.untrusted_output(), untrusted, "{name}");
        assert_eq!(t.category(), ToolCategory::App, "{name}");
    }
}

#[test]
fn inspect_targets_the_app_and_refuses_farrx_itself() {
    let t = tool("ui_inspect");
    let p = t.prepare(&json!({"app": " notepad.exe "})).unwrap();
    assert_eq!(
        p.targets,
        [crate::policy::Target::App("notepad.exe".into())]
    );
    assert!(p.action.contains("notepad.exe"));
    for farrx in ["farrx.exe", "Farrx"] {
        assert_eq!(
            t.prepare(&json!({"app": farrx})).unwrap_err(),
            FARRX_REFUSAL
        );
    }
    assert!(t.prepare(&json!({"app": ""})).is_err());
    assert!(t.prepare(&json!({"app": "a.exe", "extra": 1})).is_err());
}

#[test]
fn inspect_is_denied_outside_the_allowlist_and_automatic_inside() {
    let t = tool("ui_inspect");
    let input = json!({"app": "notepad.exe"});
    for s in [
        settings(&["calc.exe"], ModifyMode::Auto),
        settings(&[], ModifyMode::Auto),
    ] {
        let d = decide(&*t, input.clone(), &s);
        assert!(
            matches!(&d, Decision::Deny { reason } if reason.contains("lista permitida")),
            "{d:?}"
        );
    }
    assert_eq!(
        decide(&*t, input, &settings(&["Notepad.exe"], ModifyMode::Confirm)),
        Decision::Allow
    );
}

#[test]
fn unknown_or_stale_refs_are_rejected_with_guidance() {
    for name in ["ui_click", "ui_click_dangerous"] {
        let e = tool(name)
            .prepare(&json!({"ref": "e999999999"}))
            .unwrap_err();
        assert!(e.contains("ui_inspect"), "{e}");
    }
    assert!(tool("ui_type")
        .prepare(&json!({"ref": "nope", "text": "x"}))
        .unwrap_err()
        .contains("ui_inspect"));
}

#[test]
fn plain_labels_click_with_modify_level_and_name_the_target() {
    let r = make_ref("Cancelar", "Button", false);
    let p = tool("ui_click").prepare(&json!({"ref": r})).unwrap();
    assert!(
        p.action.contains("«Cancelar»")
            && p.action.contains("Button")
            && p.action.contains("notepad.exe")
    );
    assert!(p.target.contains("notepad.exe") && p.target.contains("Bloc de notas"));
    assert_eq!(
        p.targets,
        [crate::policy::Target::App("notepad.exe".into())]
    );
    let t = tool("ui_click");
    assert_eq!(
        decide(
            &*t,
            json!({"ref": r}),
            &settings(&["notepad.exe"], ModifyMode::Auto)
        ),
        Decision::Allow
    );
    assert_eq!(
        decide(
            &*t,
            json!({"ref": r}),
            &settings(&["notepad.exe"], ModifyMode::Confirm)
        )
        .kind(),
        "confirm"
    );
}

#[test]
fn send_delete_like_and_unnamed_controls_need_ui_click_dangerous() {
    for label in ["Enviar", "Eliminar", "Delete", "Aceptar", "Publicar", ""] {
        let r = make_ref(label, "Button", false);
        let e = tool("ui_click").prepare(&json!({"ref": r})).unwrap_err();
        assert!(e.contains("ui_click_dangerous"), "{label}: {e}");
        let d = tool("ui_click_dangerous");
        let p = d.prepare(&json!({"ref": r})).unwrap();
        assert!(p.action.contains("Hacer clic"));
        // Always confirmed, even in automatic mode (S4).
        let s = settings(&["notepad.exe"], ModifyMode::Auto);
        assert_eq!(
            decide(&*d, json!({"ref": r}), &s).kind(),
            "confirm",
            "{label}"
        );
    }
}

#[test]
fn purchase_labels_are_refused_by_both_click_tools() {
    for label in ["Comprar ahora", "Pagar", "Buy now"] {
        let r = make_ref(label, "Button", false);
        for name in ["ui_click", "ui_click_dangerous"] {
            let e = tool(name).prepare(&json!({"ref": r})).unwrap_err();
            assert_eq!(e, PURCHASE_MESSAGE, "{name} {label}");
        }
    }
    let list = make_ref("Opciones", "List", false);
    assert_eq!(
        tool("ui_select")
            .prepare(&json!({"ref": list, "item": "Pagar ahora"}))
            .unwrap_err(),
        PURCHASE_MESSAGE
    );
}

#[test]
fn typing_shows_the_exact_text_and_refuses_password_controls() {
    let edit = make_ref("Texto", "Edit", false);
    let t = tool("ui_type");
    let p = t
        .prepare(&json!({"ref": edit, "text": "Hola «mundo»\nlínea 2"}))
        .unwrap();
    assert!(p.action.contains("«Hola «mundo»\nlínea 2»"), "{}", p.action);
    assert!(p.action.contains("«Texto»") && p.action.contains("notepad.exe"));
    assert_eq!(p.input["text"], json!("Hola «mundo»\nlínea 2"));

    let pw = make_ref("Contraseña", "Edit", true);
    assert_eq!(
        t.prepare(&json!({"ref": pw, "text": "x"})).unwrap_err(),
        PASSWORD_REFUSAL
    );
    let long = "a".repeat(2001);
    assert!(t.prepare(&json!({"ref": edit, "text": long})).is_err());
    // Modify level: confirmed in confirm mode, automatic otherwise.
    let input = json!({"ref": edit, "text": "x"});
    assert_eq!(
        decide(
            &*t,
            input.clone(),
            &settings(&["notepad.exe"], ModifyMode::Confirm)
        )
        .kind(),
        "confirm"
    );
    assert_eq!(
        decide(&*t, input, &settings(&["notepad.exe"], ModifyMode::Auto)),
        Decision::Allow
    );
}

#[test]
fn select_names_the_item_and_container() {
    let list = make_ref("Lista", "List", false);
    let p = tool("ui_select")
        .prepare(&json!({"ref": list, "item": " Opción 2 "}))
        .unwrap();
    assert!(
        p.action.contains("«Opción 2»") && p.action.contains("«Lista»"),
        "{}",
        p.action
    );
}

// ---------------------------------------------------------------- through the runner

fn ui_tools() -> Vec<Arc<dyn Tool>> {
    let r = registry();
    ["ui_click", "ui_click_dangerous", "ui_type"]
        .iter()
        .map(|n| r.get(n).unwrap())
        .collect()
}

fn tool_results(h: &Harness) -> Vec<(String, bool)> {
    use crate::llm::LlmContentBlock;
    let reqs = h.provider.requests.lock().unwrap();
    reqs.last()
        .unwrap()
        .messages
        .last()
        .unwrap()
        .content
        .iter()
        .filter_map(|b| match b {
            LlmContentBlock::ToolResult {
                content, is_error, ..
            } => Some((content.clone(), *is_error)),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn the_runner_refuses_purchase_labels_and_routes_send_to_the_dangerous_tool() {
    let buy = make_ref("Comprar ahora", "Button", false);
    let send = make_ref("Enviar", "Button", false);
    let provider = FakeProvider::new(vec![
        tools_step(vec![
            ("ui_click_dangerous", json!({"ref": buy})),
            ("ui_click", json!({"ref": send})),
        ]),
        text_step("fin"),
    ]);
    let h = Harness::new(provider, ui_tools());
    h.settings
        .update(json!({"allowedApps": ["notepad.exe"]}))
        .unwrap();
    // The confirmation queue is never needed: all three are refused before the policy.
    let (status, _) = h.run("haz clic").await;
    assert_eq!(status, TaskStatus::Completed);
    let r = tool_results(&h);
    assert_eq!(r.len(), 2);
    assert!(r[0].1 && r[0].0.contains(PURCHASE_MESSAGE), "{:?}", r[0]);
    assert!(
        r[1].1 && r[1].0.contains("ui_click_dangerous"),
        "{:?}",
        r[1]
    );
    assert!(h
        .emitter
        .events()
        .iter()
        .all(|e| !matches!(e, crate::types::AgentEvent::ConfirmRequest { .. })));
}

#[tokio::test]
async fn the_runner_never_types_into_a_password_control() {
    let pw = make_ref("Clave", "Edit", true);
    let provider = FakeProvider::new(vec![
        tool_step("ui_type", json!({"ref": pw, "text": "secreto"})),
        text_step("fin"),
    ]);
    let h = Harness::new(provider, ui_tools());
    h.settings
        .update(json!({"allowedApps": ["notepad.exe"], "modifyMode": "auto"}))
        .unwrap();
    let (status, _) = h.run("escribe la clave").await;
    assert_eq!(status, TaskStatus::Completed);
    let r = tool_results(&h);
    assert!(r[0].1 && r[0].0.contains("contraseña"), "{:?}", r[0]);
    assert!(h.tool_audit().iter().all(|e| !e.action.contains("secreto")));
}

#[tokio::test]
async fn a_dangerous_click_asks_the_user_even_in_auto_mode_and_rejection_stops_it() {
    let send = make_ref("Enviar", "Button", false);
    let provider = FakeProvider::new(vec![
        tool_step("ui_click_dangerous", json!({"ref": send})),
        text_step("fin"),
    ]);
    let h = Harness::new(provider, ui_tools());
    h.settings
        .update(json!({"allowedApps": ["notepad.exe"], "modifyMode": "auto"}))
        .unwrap();
    h.auto_respond(false);
    h.run("envía").await;
    let confirms: Vec<_> = h
        .emitter
        .events()
        .into_iter()
        .filter_map(|e| match e {
            crate::types::AgentEvent::ConfirmRequest { request } => Some(request),
            _ => None,
        })
        .collect();
    assert_eq!(confirms.len(), 1);
    assert_eq!(confirms[0].tool, "ui_click_dangerous");
    assert!(confirms[0].action.contains("«Enviar»") && confirms[0].target.contains("notepad.exe"));
    let r = tool_results(&h);
    assert!(r[0].1 && r[0].0.contains("rechazó"), "{:?}", r[0]);
}

#[tokio::test]
async fn an_app_outside_the_allowlist_is_denied_by_the_runner() {
    let edit = make_ref("Texto", "Edit", false);
    let provider = FakeProvider::new(vec![
        tool_step("ui_type", json!({"ref": edit, "text": "hola"})),
        text_step("fin"),
    ]);
    let h = Harness::new(provider, ui_tools());
    h.settings
        .update(json!({"allowedApps": ["calc.exe"]}))
        .unwrap();
    h.run("escribe").await;
    let r = tool_results(&h);
    assert!(r[0].1 && r[0].0.contains("lista permitida"), "{:?}", r[0]);
}

// ---------------------------------------------------------------- real Windows (Notepad)

mod live {
    use std::time::{Duration, Instant};

    use super::*;
    use crate::tools::screen;
    use crate::tools::system::test_support::{ctx, run};
    use crate::tools::ui::winapi::{visible_windows, WinInfo};

    fn notepad_windows() -> Vec<WinInfo> {
        visible_windows()
            .into_iter()
            .filter(|w| w.exe_path.to_lowercase().ends_with("notepad.exe"))
            .collect()
    }

    fn post_close(hwnd: isize) {
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};
        unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd as *mut std::ffi::c_void)),
                WM_CLOSE,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }

    fn kill_window_process(hwnd: isize) {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(HWND(hwnd as *mut std::ffi::c_void), Some(&mut pid));
        }
        if pid != 0 {
            let _ = std::process::Command::new("taskkill")
                .args(["/F", "/PID", &pid.to_string()])
                .output();
        }
    }

    fn ref_of(tree: &str, kinds: &[&str]) -> Option<String> {
        tree.lines().find_map(|l| {
            let l = l.trim_start();
            let (r, rest) = l.strip_prefix('[')?.split_once("] ")?;
            kinds
                .iter()
                .any(|k| rest.starts_with(k))
                .then(|| r.to_string())
        })
    }

    /// Opens a fresh Notepad, drives it through UI Automation, captures it and closes it
    /// without saving. Skipped when the user already has a Notepad open (never touch it).
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "abre y cierra Bloc de notas real: cargo test --lib live_notepad -- --ignored"]
    async fn live_notepad_inspect_type_capture_and_close() {
        if !notepad_windows().is_empty() {
            eprintln!("SALTADO: ya hay un Bloc de notas abierto; no se toca.");
            return;
        }
        let mut launcher = std::process::Command::new("notepad.exe")
            .spawn()
            .expect("spawn");
        let started = Instant::now();
        let win = loop {
            if let Some(w) = notepad_windows().into_iter().next() {
                break w;
            }
            assert!(
                started.elapsed() < Duration::from_secs(15),
                "Notepad no abrió"
            );
            tokio::time::sleep(Duration::from_millis(200)).await;
        };
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let c = ctx();
        let result = async {
            let inspect = tool("ui_inspect");
            let out = run(&*inspect, json!({"app": "notepad.exe"}), &c).await;
            assert!(out.ok, "{}", out.content);
            let edit = ref_of(&out.content, &["Edit", "Document"])
                .unwrap_or_else(|| panic!("sin campo de texto:\n{}", out.content));

            let text = "Farrx prueba UIA ñ 123";
            let typed = run(&*tool("ui_type"), json!({"ref": edit, "text": text}), &c).await;
            assert!(typed.ok, "{}", typed.content);

            let again = run(&*inspect, json!({"app": "notepad.exe"}), &c).await;
            assert!(again.ok, "{}", again.content);
            assert!(
                again.content.contains(text),
                "valor no leído:\n{}",
                again.content
            );

            let shot = run(
                &*crate::tools::screen::all()
                    .into_iter()
                    .find(|t| t.name() == "screen_capture")
                    .unwrap(),
                json!({"app": "notepad.exe"}),
                &c,
            )
            .await;
            assert!(shot.ok, "{}", shot.content);
            let imgs = screen::take_images(&c.task_id);
            assert_eq!(imgs.len(), 1);
            use base64::Engine;
            let png = base64::engine::general_purpose::STANDARD
                .decode(&imgs[0].data_base64)
                .unwrap();
            assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
            let dec = png::Decoder::new(std::io::Cursor::new(png))
                .read_info()
                .unwrap();
            let info = dec.info();
            assert!(
                info.width >= 200
                    && info.height >= 100
                    && info.width <= 1568
                    && info.height <= 1568
            );
            assert!(imgs[0].caption.starts_with("Captura de notepad.exe ("));
        }
        .await;

        // Close without saving, whatever happened above.
        post_close(win.hwnd);
        let deadline = Instant::now() + Duration::from_secs(6);
        while Instant::now() < deadline {
            let ws = notepad_windows();
            if ws.is_empty() {
                break;
            }
            let c2 = ctx();
            if let Ok(tree) = tool("ui_inspect").prepare(&json!({"app": "notepad.exe"})) {
                let out = tool("ui_inspect").execute(&tree, &c2).await;
                if out.ok {
                    let no = out.content.lines().find_map(|l| {
                        let l = l.trim_start();
                        let (r, rest) = l.strip_prefix('[')?.split_once("] ")?;
                        (rest.starts_with("Button")
                            && (rest.contains("No guardar") || rest.contains("Don't save")))
                        .then(|| r.to_string())
                    });
                    if let Some(r) = no {
                        let _ = run(&*tool("ui_click"), json!({"ref": r}), &c2).await;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        for w in notepad_windows() {
            kill_window_process(w.hwnd); // only the window this test opened
        }
        let _ = launcher.try_wait();
        result
    }
}
