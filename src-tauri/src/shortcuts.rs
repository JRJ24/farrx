//! Global shortcuts (S2, S12): toggle the window and stop everything.

use tauri::{AppHandle, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use crate::commands::AppState;
use crate::types::{Settings, ShortcutStatus};
use crate::voice::service::TOGGLE_EVENT;
use tauri::Emitter as _;

pub fn toggle_window(app: &AppHandle) {
    let Some(w) = app.get_webview_window("main") else {
        return;
    };
    if w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false) {
        let _ = w.hide();
    } else {
        show_window(app);
    }
}

pub fn show_window(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

/// Kill switch: also used by the tray menu "Detener todo".
pub fn stop_all(app: &AppHandle) {
    // Same as the UI stop button: cancel the task (chat or routine), clear the routine queue
    // and kill the browser at once (S12).
    app.state::<AppState>().stop_everything();
}

/// Dictation shortcut: shows the window and tells it to start or stop recording.
pub fn toggle_voice(app: &AppHandle) {
    show_window(app);
    let _ = app.emit_to("main", TOGGLE_EVENT, ());
}

fn register(app: &AppHandle, accelerator: &str, action: fn(&AppHandle)) -> bool {
    let Ok(shortcut) = accelerator.parse::<Shortcut>() else {
        return false;
    };
    app.global_shortcut()
        .on_shortcut(shortcut, move |app, _shortcut, event| {
            if event.state() == ShortcutState::Pressed {
                action(app);
            }
        })
        .is_ok()
}

/// Replaces every registered shortcut and reports which ones succeeded.
pub fn register_shortcuts(app: &AppHandle, settings: &Settings) -> ShortcutStatus {
    let shortcuts = &settings.shortcuts;
    let _ = app.global_shortcut().unregister_all();
    ShortcutStatus {
        toggle_window: register(app, &shortcuts.toggle_window, toggle_window),
        stop_all: register(app, &shortcuts.stop_all, stop_all),
        voice: register(app, &settings.voice_shortcut, toggle_voice),
    }
}
