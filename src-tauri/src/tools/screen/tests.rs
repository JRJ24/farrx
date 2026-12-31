use std::sync::Arc;

use serde_json::{json, Value};

use crate::policy::{evaluate_policy, Decision, PolicyRequest, Target, ToolCategory};
use crate::storage::settings::default_settings;
use crate::tools::ui::winapi::FARRX_REFUSAL;
use crate::tools::{Tool, ToolRegistry};
use crate::types::{ModifyMode, RiskLevel, Settings};

fn tool(name: &str) -> Arc<dyn Tool> {
    let mut r = ToolRegistry::new();
    super::register(&mut r).unwrap();
    r.get(name).unwrap_or_else(|| panic!("falta {name}"))
}

fn settings(apps: &[&str], mode: ModifyMode, confirm_shots: bool) -> Settings {
    Settings {
        allowed_apps: apps.iter().map(|s| s.to_string()).collect(),
        modify_mode: mode,
        confirm_screenshots: confirm_shots,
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
fn registers_three_dangerous_screen_tools() {
    let mut r = ToolRegistry::new();
    super::register(&mut r).unwrap();
    let names: Vec<_> = r.specs().into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["keyboard_type", "mouse_click", "screen_capture"]);
    for n in names {
        let t = r.get(&n).unwrap();
        assert_eq!(t.level(), RiskLevel::Dangerous, "{n}");
        assert_eq!(t.category(), ToolCategory::Screen, "{n}");
    }
}

#[test]
fn screenshots_always_ask_whatever_the_settings_and_never_for_other_apps() {
    let t = tool("screen_capture");
    let input = json!({"app": "notepad.exe"});
    for mode in [ModifyMode::Auto, ModifyMode::Confirm] {
        for confirm_shots in [true, false] {
            let s = settings(&["notepad.exe"], mode, confirm_shots);
            assert_eq!(
                decide(&*t, input.clone(), &s).kind(),
                "confirm",
                "{mode:?} {confirm_shots}"
            );
        }
    }
    let d = decide(
        &*t,
        input,
        &settings(&["calc.exe"], ModifyMode::Auto, false),
    );
    assert!(
        matches!(&d, Decision::Deny { reason } if reason.contains("lista permitida")),
        "{d:?}"
    );
}

#[test]
fn the_screenshot_action_says_it_goes_to_the_api() {
    let p = tool("screen_capture")
        .prepare(&json!({"app": "notepad.exe"}))
        .unwrap();
    assert!(
        p.action.contains("captura")
            && p.action.contains("Claude")
            && p.action.contains("notepad.exe"),
        "{}",
        p.action
    );
    assert_eq!(p.targets, [Target::App("notepad.exe".into())]);
    assert!(tool("screen_capture").untrusted_output());
}

#[test]
fn farrx_is_never_a_screen_target() {
    for name in ["screen_capture", "mouse_click", "keyboard_type"] {
        let input = match name {
            "mouse_click" => json!({"app": "farrx.exe", "x": 1, "y": 1}),
            "keyboard_type" => json!({"app": "farrx.exe", "text": "x"}),
            _ => json!({"app": "farrx.exe"}),
        };
        assert_eq!(
            tool(name).prepare(&input).unwrap_err(),
            FARRX_REFUSAL,
            "{name}"
        );
    }
}

#[test]
fn mouse_click_validates_coordinates_and_button() {
    let t = tool("mouse_click");
    let p = t
        .prepare(&json!({"app": "notepad.exe", "x": 10, "y": 20}))
        .unwrap();
    assert!(
        p.action.contains("(10, 20)") && p.action.contains("notepad.exe"),
        "{}",
        p.action
    );
    assert_eq!(p.input["button"], json!("left"));
    let r = t
        .prepare(&json!({"app": "notepad.exe", "x": 1, "y": 2, "button": "right"}))
        .unwrap();
    assert!(r.action.contains("clic derecho"));
    for bad in [
        json!({"app": "n.exe", "x": -1, "y": 0}),
        json!({"app": "n.exe", "x": 0, "y": 1000000}),
        json!({"app": "n.exe", "x": 0, "y": 0, "button": "middle"}),
        json!({"app": "n.exe", "x": 0}),
        json!({"app": "n.exe", "x": 1.5, "y": 0}),
    ] {
        assert!(t.prepare(&bad).is_err(), "{bad}");
    }
    let s = settings(&["notepad.exe"], ModifyMode::Auto, false);
    assert_eq!(
        decide(&*t, json!({"app": "notepad.exe", "x": 1, "y": 1}), &s).kind(),
        "confirm"
    );
}

#[test]
fn keyboard_type_shows_the_exact_text_and_bounds_it() {
    let t = tool("keyboard_type");
    let p = t
        .prepare(&json!({"app": "notepad.exe", "text": "Hola\nmundo"}))
        .unwrap();
    assert!(p.action.contains("«Hola\nmundo»"), "{}", p.action);
    assert!(t
        .prepare(&json!({"app": "notepad.exe", "text": ""}))
        .is_err());
    assert!(t
        .prepare(&json!({"app": "notepad.exe", "text": "a".repeat(2001)}))
        .is_err());
    let s = settings(&["notepad.exe"], ModifyMode::Auto, false);
    assert_eq!(
        decide(&*t, json!({"app": "notepad.exe", "text": "x"}), &s).kind(),
        "confirm"
    );
}

#[test]
fn stashed_images_are_taken_once_per_task() {
    let img = |c: &str| super::ScreenImage {
        media_type: "image/png".into(),
        data_base64: "AAAA".into(),
        caption: c.into(),
    };
    super::stash_image("task-a", img("uno"));
    super::stash_image("task-b", img("otro"));
    let a = super::take_images("task-a");
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].caption, "uno");
    assert!(super::take_images("task-a").is_empty());
    assert_eq!(super::take_images("task-b").len(), 1);
    // Debug output never contains the bytes.
    assert!(!format!("{:?}", img("x")).contains("AAAA"));
}
