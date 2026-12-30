//! Apps, commands, clipboard and notifications (Phase 2, T7).

mod apps;
mod clipboard;
mod shell;
mod win;

use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use super::{Notifier, ToolRegistry};

/// Registers all system tools.
pub fn register(registry: &mut ToolRegistry, notifier: Arc<dyn Notifier>) -> Result<(), String> {
    for t in apps::all()
        .into_iter()
        .chain(shell::all())
        .chain(clipboard::all(notifier))
    {
        registry.register(t)?;
    }
    Ok(())
}

/// Strict input parsing shared by the system tools (unknown fields are rejected by each struct).
fn parse<T: for<'de> Deserialize<'de>>(input: &Value, what: &str) -> Result<T, String> {
    serde_json::from_value(input.clone())
        .map_err(|_| format!("Parámetros no válidos para «{what}»: revisa los campos y sus tipos."))
}

/// TOCTOU guard (S7) for the system tools: `execute()` must not act on a path whose real
/// location is no longer the one prepared, confirmed and checked by the policy.
fn recheck_path(prepared: &str) -> Result<(), String> {
    match crate::policy::realpath::resolve_existing(prepared) {
        Ok(real) if real.to_lowercase() == prepared.to_lowercase() => Ok(()),
        _ => Err(format!(
            "La ruta «{prepared}» cambió desde la confirmación (una carpeta o un enlace fue reemplazado); se cancela la operación por seguridad."
        )),
    }
}

/// Trims and checks a string length in characters.
fn bounded(label: &str, v: &str, min: usize, max: usize) -> Result<String, String> {
    let t = v.trim();
    let n = t.chars().count();
    if n < min || n > max {
        return Err(format!(
            "«{label}» debe tener entre {min} y {max} caracteres."
        ));
    }
    Ok(t.to_string())
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::Arc;

    use serde_json::Value;
    use tokio_util::sync::CancellationToken;

    use crate::emitter::{CollectingEmitter, Emitter};
    use crate::storage::settings::default_settings;
    use crate::tools::{PlanHandle, Tool, ToolCtx, ToolResult};
    use crate::types::Settings;

    pub fn ctx_with(settings: Settings, cancel: CancellationToken) -> ToolCtx {
        let em: Arc<dyn Emitter> = Arc::new(CollectingEmitter::default());
        ToolCtx {
            task_id: "t".into(),
            cancel,
            settings,
            plan: Arc::new(PlanHandle::new("t", em.clone())),
            emitter: em,
        }
    }

    pub fn ctx() -> ToolCtx {
        ctx_with(default_settings(), CancellationToken::new())
    }

    pub async fn run(tool: &dyn Tool, input: Value, ctx: &ToolCtx) -> ToolResult {
        let p = tool.prepare(&input).expect("prepare");
        tool.execute(&p, ctx).await
    }
}

#[cfg(test)]
mod policy_tests {
    //! The runner feeds `Prepared.targets` to `evaluate_policy`; these tests do the
    //! same (the runner's Harness is private to `agent`).
    use std::sync::Arc;

    use serde_json::{json, Value};

    use crate::policy::{evaluate_policy, Decision, PolicyRequest};
    use crate::storage::settings::default_settings;
    use crate::tools::Tool;
    use crate::types::Settings;

    fn decide(tool: &dyn Tool, input: Value, settings: &Settings) -> Decision {
        let p = tool.prepare(&input).expect("prepare");
        evaluate_policy(&PolicyRequest {
            tool: tool.name(),
            level: tool.level(),
            category: tool.category(),
            targets: &p.targets,
            tainted: false,
            settings,
            action_text: Some(&p.action),
        })
    }

    fn with(apps: &[&str], folders: &[String]) -> Settings {
        Settings {
            allowed_apps: apps.iter().map(|s| s.to_string()).collect(),
            allowed_folders: folders.to_vec(),
            ..default_settings()
        }
    }

    #[test]
    fn apps_outside_the_allowlist_are_denied() {
        let open = super::apps::all();
        let by = |n: &str| open.iter().find(|t| t.name() == n).unwrap().clone();
        for tool in ["apps_open", "apps_close"] {
            let t = by(tool);
            for s in [with(&["calc.exe"], &[]), with(&[], &[])] {
                let d = decide(&*t, json!({"name": "notepad.exe"}), &s);
                assert!(
                    matches!(&d, Decision::Deny { reason } if reason.contains("lista permitida")),
                    "{tool}: {d:?}"
                );
            }
            let d = decide(
                &*t,
                json!({"name": "Notepad.exe"}),
                &with(&["notepad.exe"], &[]),
            );
            assert_eq!(d.kind(), "confirm", "{tool} (modify, modo confirmar)");
        }
        let list = by("apps_list_running");
        assert_eq!(decide(&*list, json!({}), &with(&[], &[])), Decision::Allow);
    }

    #[test]
    fn shell_cwd_outside_allowed_folders_is_denied_and_inside_always_confirms() {
        let dir = std::env::temp_dir().join(format!("farrx-pol-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let cwd = dir.to_string_lossy().to_string();
        let shell = super::shell::all().remove(0);
        let input = json!({"command": "echo hola", "cwd": cwd});
        let d = decide(
            &*shell,
            input.clone(),
            &with(&[], &["C:\\Users\\nadie\\Docs".into()]),
        );
        assert!(
            matches!(&d, Decision::Deny { reason } if reason.contains("lista permitida")),
            "{d:?}"
        );
        let mut s = with(&[], std::slice::from_ref(&cwd));
        s.modify_mode = crate::types::ModifyMode::Auto;
        assert_eq!(decide(&*shell, input, &s).kind(), "confirm");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn registers_all_system_tools() {
        struct N;
        impl crate::tools::Notifier for N {
            fn notify(&self, _: &str, _: &str) -> Result<(), String> {
                Ok(())
            }
        }
        let mut r = crate::tools::ToolRegistry::new();
        super::register(&mut r, Arc::new(N)).unwrap();
        let names: Vec<_> = r.specs().into_iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            [
                "apps_close",
                "apps_list_running",
                "apps_open",
                "clipboard_read",
                "clipboard_write",
                "notify",
                "shell_run"
            ]
        );
    }
}
