//! Farrx core: agent, policy, storage and the Tauri shell.

pub mod agent;
pub mod browser;
pub mod commands;
pub mod confirm;
pub mod connectors;
pub mod emitter;
pub mod llm;
pub mod policy;
pub mod secrets;
pub mod shortcuts;
pub mod storage;
pub mod tools;
pub mod types;
pub mod validation;

use std::sync::{Arc, Mutex};

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter as _, Manager, WebviewWindowBuilder, WindowEvent};

use agent::{AgentRunner, RunnerDeps};
use browser::{BridgeConfig, BrowserBridge};
use commands::AppState;
use confirm::ConfirmationBroker;
use connectors::{ConnectorManager, ConnectorTools};
use emitter::Emitter;
use llm::anthropic::AnthropicProvider;
use secrets::SecretStore;
use storage::{open_database, AuditRepo, ConnectorStore, ConversationsRepo, SettingsRepo};
use tools::ToolRegistry;
use types::{AgentEvent, ShortcutStatus};

/// Event channel name (contract: `AGENT_EVENT` in `src/shared/commands.ts`).
pub const AGENT_EVENT: &str = "agent-event";

/// Sends agent events to the main window.
struct TauriEmitter(AppHandle);

impl Emitter for TauriEmitter {
    fn emit(&self, event: AgentEvent) {
        let _ = self.0.emit_to("main", AGENT_EVENT, event);
    }
}

/// The webview may only show the bundled app (or the dev server in debug builds).
pub fn is_allowed_navigation(url: &url::Url) -> bool {
    match url.scheme() {
        "tauri" => true,
        "http" | "https" => {
            let host = url.host_str().unwrap_or("");
            host == "tauri.localhost"
                || (cfg!(debug_assertions) && host == "127.0.0.1" && url.port() == Some(1420))
        }
        _ => false,
    }
}

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    let toggle = MenuItem::with_id(app, "toggle", "Mostrar/Ocultar", true, None::<&str>)?;
    let stop = MenuItem::with_id(app, "stop", "Detener todo", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Salir", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&toggle, &stop, &quit])?;
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("Farrx")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "toggle" => shortcuts::toggle_window(app),
            "stop" => shortcuts::stop_all(app),
            "quit" => {
                shortcuts::stop_all(app);
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                shortcuts::toggle_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let handle = app.handle().clone();
    let data_dir = app.path().app_data_dir()?;
    std::fs::create_dir_all(&data_dir)?;
    let db = open_database(&data_dir.join("farrx.db"))?;

    let emitter: Arc<dyn Emitter> = Arc::new(TauriEmitter(handle.clone()));
    let (publish_em, resolved_em) = (emitter.clone(), emitter.clone());
    let broker = ConfirmationBroker::new(
        Box::new(move |request| publish_em.emit(AgentEvent::ConfirmRequest { request })),
        confirm::DEFAULT_TIMEOUT,
        Some(Box::new(move |id, approved| {
            resolved_em.emit(AgentEvent::ConfirmResolved {
                id: id.to_string(),
                approved,
            });
        })),
    );
    let browser = BrowserBridge::new(BridgeConfig::for_app(
        &data_dir,
        app.path().resource_dir().ok(),
    ));
    let secret_store = Arc::new(SecretStore::new(data_dir));
    let credential_source = {
        let store = secret_store.clone();
        Arc::new(move || store.api_key())
    };
    let settings = SettingsRepo::new(db.clone());
    let audit = AuditRepo::new(db.clone());
    let connectors = ConnectorManager::new(ConnectorStore::new(db.clone()), secret_store.clone());
    let conversations = ConversationsRepo::new(db);
    let runner = AgentRunner::new(RunnerDeps {
        provider: Arc::new(AnthropicProvider::new(credential_source)),
        registry: Arc::new(build_registry(
            &handle,
            browser.clone(),
            connectors.clone(),
        )?),
        broker: broker.clone(),
        emitter,
        settings: settings.clone(),
        audit: audit.clone(),
        conversations: conversations.clone(),
    });
    let initial = settings.get();
    app.manage(AppState {
        runner,
        broker,
        settings,
        audit,
        conversations,
        secrets: secret_store,
        browser,
        connectors,
        shortcut_status: Mutex::new(ShortcutStatus {
            toggle_window: false,
            stop_all: false,
        }),
    });

    let window_config = app
        .config()
        .app
        .windows
        .first()
        .ok_or("falta la configuración de la ventana principal")?
        .clone();
    WebviewWindowBuilder::from_config(app.handle(), &window_config)?
        .on_navigation(is_allowed_navigation)
        .build()?;

    build_tray(app)?;
    let status = shortcuts::register_shortcuts(&handle, &initial.shortcuts);
    *handle
        .state::<AppState>()
        .shortcut_status
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = status;
    Ok(())
}

pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .setup(setup)
        .on_window_event(|window, event| {
            // Closing hides to the tray; quitting is only from the tray menu.
            if let WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::chat_send,
            commands::chat_list_conversations,
            commands::chat_get_messages,
            commands::chat_delete_conversation,
            commands::agent_stop,
            commands::confirm_respond,
            commands::audit_list,
            commands::egress_list,
            commands::settings_get,
            commands::settings_update,
            commands::secrets_status,
            commands::secrets_set_api_key,
            commands::secrets_clear_api_key,
            commands::app_shortcut_status,
            commands::window_set_pinned,
            commands::dialog_pick_folder,
            commands::browser_open_login,
            commands::connectors_list,
            commands::connectors_save,
            commands::connectors_remove,
            commands::connectors_set_secret,
            commands::connectors_test,
            commands::connectors_set_tool_level,
        ])
        .build(tauri::generate_context!())
        .expect("error al iniciar Farrx");
    app.run(|handle, event| {
        // No connector process may outlive the app (S12).
        if let tauri::RunEvent::Exit = event {
            let connectors = handle.state::<AppState>().connectors.clone();
            tauri::async_runtime::block_on(connectors.shutdown());
        }
    });
}

/// Desktop notifications through the Tauri notification plugin.
struct TauriNotifier(tauri::AppHandle);

impl tools::Notifier for TauriNotifier {
    fn notify(&self, title: &str, body: &str) -> Result<(), String> {
        use tauri_plugin_notification::NotificationExt;
        self.0
            .notification()
            .builder()
            .title(title)
            .body(body)
            .show()
            .map_err(|e| format!("No se pudo mostrar la notificación: {e}"))
    }
}

/// All tools the agent may use. Unknown names never execute (registry).
fn build_registry(
    handle: &tauri::AppHandle,
    browser: Arc<BrowserBridge>,
    connectors: Arc<ConnectorManager>,
) -> Result<ToolRegistry, String> {
    let mut registry = ToolRegistry::with_agent_tools();
    tools::fs::register(&mut registry)?;
    tools::system::register(&mut registry, Arc::new(TauriNotifier(handle.clone())))?;
    tools::web::register(&mut registry, browser)?;
    // Connector tools appear and disappear as the user changes connectors (S20).
    registry.add_source(Arc::new(ConnectorTools(connectors)));
    Ok(registry)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed(u: &str) -> bool {
        is_allowed_navigation(&url::Url::parse(u).unwrap())
    }

    #[test]
    fn only_the_app_origin_may_be_navigated_to() {
        assert!(allowed("tauri://localhost/index.html"));
        assert!(allowed("http://tauri.localhost/"));
        assert!(allowed("https://tauri.localhost/x"));
        assert!(!allowed("https://example.org/"));
        assert!(!allowed("http://tauri.localhost.evil.example/"));
        assert!(!allowed("file:///C:/Windows/win.ini"));
        assert!(!allowed("javascript:alert(1)"));
        assert!(!allowed("data:text/html,hola"));
    }

    #[test]
    fn dev_server_is_only_allowed_in_debug_builds() {
        assert_eq!(allowed("http://127.0.0.1:1420/"), cfg!(debug_assertions));
        assert!(!allowed("http://127.0.0.1:9999/"));
    }
}
