//! Farrx core: agent, policy, storage and the Tauri shell.

pub mod agent;
pub mod browser;
pub mod commands;
pub mod confirm;
pub mod connectors;
pub mod emitter;
pub mod llm;
pub mod memory;
pub mod policy;
pub mod routines;
pub mod secrets;
pub mod shortcuts;
pub mod storage;
pub mod tools;
pub mod types;
pub mod updater;
pub mod validation;
pub mod voice;
pub mod web_accounts;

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
use llm::configured::ConfiguredProvider;
use routines::autostart::{self, AutostartControl};
use routines::notify::HiddenConfirmNotice;
use routines::{RoutineService, Scheduler, SystemClock};
use secrets::SecretStore;
use storage::{
    open_database, AuditRepo, ConnectorStore, ConversationsRepo, MemoryRepo, RoutinesRepo,
    SettingsRepo,
};
use tools::ToolRegistry;
use types::{AgentEvent, ShortcutStatus};
use voice::service::VoiceService;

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

/// WebView2 permission policy: the microphone (dictation, S25) only for the app's own page;
/// every other permission, and the microphone for any other page, is denied.
pub fn permission_response(
    kind: tauri::webview::PermissionKind,
    page: Option<&url::Url>,
) -> tauri::webview::PermissionResponse {
    use tauri::webview::{PermissionKind, PermissionResponse};
    match kind {
        PermissionKind::Microphone if page.is_some_and(is_allowed_navigation) => {
            PermissionResponse::Allow
        }
        _ => PermissionResponse::Deny,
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
    // Routines run with the window hidden in the tray: a confirmation then raises a Windows
    // notification. It stays pending in the window and the broker timeout still rejects it.
    let hidden_notice = {
        let visible_handle = handle.clone();
        HiddenConfirmNotice::new(
            Arc::new(TauriNotifier(handle.clone())),
            Box::new(move || {
                visible_handle.get_webview_window("main").is_some_and(|w| {
                    w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false)
                })
            }),
        )
    };
    let broker = ConfirmationBroker::new(
        Box::new(move |request| {
            hidden_notice.on_request(&request);
            publish_em.emit(AgentEvent::ConfirmRequest { request });
        }),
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
    let voice = Arc::new(VoiceService::new(
        voice::service::engine_for_app(&data_dir, app.path().resource_dir().ok().as_deref()),
        AuditRepo::new(db.clone()),
    ));
    app.manage(updater::UpdaterState::new(&data_dir));
    let secret_store = Arc::new(SecretStore::new(data_dir));
    let settings = SettingsRepo::new(db.clone());
    // One router for every provider: it reads the selected provider and model from the settings
    // on each call and the matching key from the encrypted store (S9, S28).
    let llm = Arc::new(ConfiguredProvider::new(settings.clone(), {
        let store = secret_store.clone();
        Arc::new(move |provider: &str| store.llm_key(provider))
    }));
    let audit = AuditRepo::new(db.clone());
    let connectors = ConnectorManager::new(ConnectorStore::new(db.clone()), secret_store.clone());
    let conversations = ConversationsRepo::new(db.clone());
    let memories = MemoryRepo::new(db.clone());
    let web_accounts = web_accounts::WebAccounts::new(
        settings.clone(),
        storage::WebAccountsRepo::new(db.clone()),
        browser.clone(),
    );
    let routines = RoutineService::new(RoutinesRepo::new(db), Arc::new(SystemClock));
    let runner = AgentRunner::new(RunnerDeps {
        provider: llm.clone(),
        registry: Arc::new(build_registry(
            &handle,
            browser.clone(),
            connectors.clone(),
            routines.clone(),
            memories.clone(),
        )?),
        broker: broker.clone(),
        emitter,
        settings: settings.clone(),
        audit: audit.clone(),
        conversations: conversations.clone(),
    });
    runner.set_memories(memories.clone());
    let scheduler = Scheduler::new(routines.clone(), runner.clone(), conversations.clone());
    let initial = settings.get();
    app.manage(AppState {
        runner,
        broker,
        settings,
        audit,
        conversations,
        secrets: secret_store,
        llm,
        browser,
        connectors,
        web_accounts,
        routines,
        scheduler: scheduler.clone(),
        memories,
        voice,
        shortcut_status: Mutex::new(ShortcutStatus {
            toggle_window: false,
            stop_all: false,
            voice: false,
        }),
    });

    let window_config = app
        .config()
        .app
        .windows
        .first()
        .ok_or("falta la configuración de la ventana principal")?
        .clone();
    // Started by Windows (`--minimized`): stay in the tray until the user opens the window.
    let minimized = autostart::launched_minimized(std::env::args());
    WebviewWindowBuilder::from_config(app.handle(), &window_config)?
        .on_navigation(is_allowed_navigation)
        .on_permission_request(|webview, kind| {
            permission_response(kind, webview.url().ok().as_ref())
        })
        .visible(!minimized)
        .build()?;

    build_tray(app)?;
    let status = shortcuts::register_shortcuts(&handle, &initial);
    *handle
        .state::<AppState>()
        .shortcut_status
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = status;

    // First run and every start: the system entry follows the setting (default: on). Debug
    // builds leave it alone so development never registers a debug binary with Windows.
    if !cfg!(debug_assertions) {
        if let Err(e) = apply_autostart(&handle, initial.start_with_windows) {
            eprintln!("{e}");
        }
    }
    // Routines run from here on, with or without a visible window (S23).
    tauri::async_runtime::spawn(scheduler.run());
    // Updates: look once at startup (if enabled) and notify; installing always needs consent.
    tauri::async_runtime::spawn(updater::startup_check(handle.clone()));
    Ok(())
}

/// The system autostart entry through the Tauri plugin.
struct TauriAutostart<'a>(&'a AppHandle);

impl AutostartControl for TauriAutostart<'_> {
    fn is_enabled(&self) -> Result<bool, String> {
        use tauri_plugin_autostart::ManagerExt;
        self.0.autolaunch().is_enabled().map_err(|e| e.to_string())
    }
    fn enable(&self) -> Result<(), String> {
        use tauri_plugin_autostart::ManagerExt;
        self.0.autolaunch().enable().map_err(|e| e.to_string())
    }
    fn disable(&self) -> Result<(), String> {
        use tauri_plugin_autostart::ManagerExt;
        self.0.autolaunch().disable().map_err(|e| e.to_string())
    }
}

/// Turns "Iniciar con Windows (minimizado)" on or off.
pub fn apply_autostart(app: &AppHandle, enabled: bool) -> Result<(), String> {
    autostart::apply(&TauriAutostart(app), enabled)
}

pub fn run() {
    let app = tauri::Builder::default()
        // Must be the first plugin: a second launch (e.g. manual start while the
        // autostarted instance runs in the tray) only shows the existing window,
        // so there is never a second scheduler on the same database.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            shortcuts::show_window(app);
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![autostart::MINIMIZED_ARG]),
        ))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        // Updates are driven from Rust commands (`updates_*`); no capability exposes these plugins to the webview.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(setup)
        .on_window_event(|window, event| {
            // Closing hides to the tray; quitting is only from the tray menu.
            if let WindowEvent::CloseRequested { api, .. } = event {
                // A transcription in flight dies with the window (S12).
                if let Some(state) = window.app_handle().try_state::<AppState>() {
                    state.voice.stop();
                }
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
            commands::llm_providers,
            commands::llm_key_status,
            commands::llm_set_key,
            commands::llm_clear_key,
            commands::llm_list_models,
            commands::llm_test,
            commands::llm_price,
            commands::app_shortcut_status,
            commands::window_set_pinned,
            commands::dialog_pick_folder,
            commands::browser_open_login,
            commands::web_accounts_list,
            commands::web_accounts_add,
            commands::web_accounts_remove,
            commands::web_accounts_open_login,
            commands::web_accounts_verify,
            commands::web_accounts_allow_domain,
            commands::connectors_list,
            commands::connectors_save,
            commands::connectors_remove,
            commands::connectors_set_secret,
            commands::connectors_test,
            commands::connectors_set_tool_level,
            commands::routines_list,
            commands::routines_save,
            commands::routines_delete,
            commands::routines_set_enabled,
            commands::routines_run_now,
            commands::routines_history,
            commands::memory_list,
            commands::memory_save,
            commands::memory_delete,
            commands::voice_status,
            commands::voice_download_model,
            commands::voice_cancel_download,
            commands::voice_delete_model,
            commands::voice_transcribe,
            commands::updates_status,
            commands::updates_set_auto_check,
            commands::updates_check,
            commands::updates_install,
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
    routines: RoutineService,
    memories: MemoryRepo,
) -> Result<ToolRegistry, String> {
    let mut registry = ToolRegistry::with_agent_tools();
    tools::fs::register(&mut registry)?;
    tools::system::register(&mut registry, Arc::new(TauriNotifier(handle.clone())))?;
    tools::web::register(&mut registry, browser)?;
    tools::routine_tools::register(&mut registry, routines)?;
    tools::memory_tools::register(&mut registry, memories)?;
    tools::ui::register(&mut registry)?;
    tools::screen::register(&mut registry)?;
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
    fn microphone_is_granted_to_the_app_origin_only() {
        use tauri::webview::{PermissionKind as K, PermissionResponse as R};
        let page = |u: &str| url::Url::parse(u).unwrap();
        assert_eq!(
            permission_response(K::Microphone, Some(&page("http://tauri.localhost/"))),
            R::Allow
        );
        assert_eq!(
            permission_response(K::Microphone, Some(&page("https://example.org/"))),
            R::Deny
        );
        assert_eq!(permission_response(K::Microphone, None), R::Deny);
        for k in [
            K::Camera,
            K::Geolocation,
            K::Notifications,
            K::ClipboardRead,
            K::Other,
        ] {
            assert_eq!(
                permission_response(k, Some(&page("http://tauri.localhost/"))),
                R::Deny,
                "{k:?}"
            );
        }
    }

    #[test]
    fn dev_server_is_only_allowed_in_debug_builds() {
        assert_eq!(allowed("http://127.0.0.1:1420/"), cfg!(debug_assertions));
        assert!(!allowed("http://127.0.0.1:9999/"));
    }
}
