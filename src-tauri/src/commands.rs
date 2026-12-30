//! The 23 Tauri commands (contract: `src/shared/commands.ts`). Each one validates
//! its input and returns `Result<T, String>` with a Spanish message on error.

use std::sync::{Arc, Mutex};

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;

use crate::agent::AgentRunner;
use crate::browser::BrowserBridge;
use crate::confirm::ConfirmationBroker;
use crate::connectors::{ConnectorInput, ConnectorManager, ConnectorView, ToolView};
use crate::secrets::SecretStore;
use crate::shortcuts;
use crate::storage::{AuditRepo, ConversationsRepo, SettingsRepo};
use crate::types::*;
use crate::validation::*;

pub const COMMANDS: [&str; 23] = [
    "chat_send",
    "chat_list_conversations",
    "chat_get_messages",
    "chat_delete_conversation",
    "agent_stop",
    "confirm_respond",
    "audit_list",
    "egress_list",
    "settings_get",
    "settings_update",
    "secrets_status",
    "secrets_set_api_key",
    "secrets_clear_api_key",
    "app_shortcut_status",
    "window_set_pinned",
    "dialog_pick_folder",
    "browser_open_login",
    "connectors_list",
    "connectors_save",
    "connectors_remove",
    "connectors_set_secret",
    "connectors_test",
    "connectors_set_tool_level",
];

pub struct AppState {
    pub runner: Arc<AgentRunner>,
    pub broker: Arc<ConfirmationBroker>,
    pub settings: SettingsRepo,
    pub audit: AuditRepo,
    pub conversations: ConversationsRepo,
    pub secrets: Arc<SecretStore>,
    pub browser: Arc<BrowserBridge>,
    pub connectors: Arc<ConnectorManager>,
    pub shortcut_status: Mutex<ShortcutStatus>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSendResult {
    task_id: String,
    conversation_id: String,
}

#[tauri::command]
pub async fn chat_send(
    state: State<'_, AppState>,
    conversation_id: Option<String>,
    text: String,
) -> Result<ChatSendResult, String> {
    let text = validate_text(&text)?;
    if let Some(id) = &conversation_id {
        validate_uuid(id)?;
    }
    let started = state.runner.start(conversation_id, &text)?;
    Ok(ChatSendResult {
        task_id: started.task_id,
        conversation_id: started.conversation_id,
    })
}

#[tauri::command]
pub fn chat_list_conversations(
    state: State<'_, AppState>,
) -> Result<Vec<ConversationSummary>, String> {
    state.conversations.list().map_err(|e| e.to_string())
}

#[tauri::command]
pub fn chat_get_messages(
    state: State<'_, AppState>,
    conversation_id: String,
) -> Result<Vec<ChatMessageView>, String> {
    validate_uuid(&conversation_id)?;
    state
        .conversations
        .list_view(&conversation_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn chat_delete_conversation(
    state: State<'_, AppState>,
    conversation_id: String,
) -> Result<(), String> {
    validate_uuid(&conversation_id)?;
    state
        .conversations
        .delete(&conversation_id)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn agent_stop(state: State<'_, AppState>) -> Result<(), String> {
    state.runner.stop();
    state.browser.kill();
    Ok(())
}

#[tauri::command]
pub fn confirm_respond(
    state: State<'_, AppState>,
    id: String,
    approved: bool,
) -> Result<(), String> {
    validate_uuid(&id)?;
    // An unknown or already resolved id is ignored on purpose.
    state.broker.respond(&id, approved);
    Ok(())
}

#[tauri::command]
pub fn audit_list(
    state: State<'_, AppState>,
    limit: i64,
    offset: i64,
) -> Result<Vec<AuditEntry>, String> {
    validate_page(limit, offset)?;
    state.audit.list(limit, offset).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn egress_list(
    state: State<'_, AppState>,
    limit: i64,
    offset: i64,
) -> Result<Vec<EgressEntry>, String> {
    validate_page(limit, offset)?;
    state
        .audit
        .list_egress(limit, offset)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn settings_get(state: State<'_, AppState>) -> Result<Settings, String> {
    Ok(state.settings.get())
}

#[tauri::command]
pub fn settings_update(
    app: AppHandle,
    state: State<'_, AppState>,
    patch: Value,
) -> Result<Settings, String> {
    let before = state.settings.get();
    let updated = state.settings.update(patch).map_err(|e| e.to_string())?;
    if updated.shortcuts != before.shortcuts {
        let status = shortcuts::register_shortcuts(&app, &updated.shortcuts);
        *state
            .shortcut_status
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = status;
    }
    Ok(updated)
}

#[tauri::command]
pub fn secrets_status(state: State<'_, AppState>) -> Result<SecretsStatus, String> {
    Ok(state.secrets.status())
}

#[tauri::command]
pub fn secrets_set_api_key(
    state: State<'_, AppState>,
    api_key: String,
) -> Result<SecretsStatus, String> {
    let key = validate_api_key(&api_key)?;
    state.secrets.set_api_key(&key)?;
    Ok(state.secrets.status())
}

#[tauri::command]
pub fn secrets_clear_api_key(state: State<'_, AppState>) -> Result<SecretsStatus, String> {
    state.secrets.clear_api_key()?;
    Ok(state.secrets.status())
}

#[tauri::command]
pub fn app_shortcut_status(state: State<'_, AppState>) -> Result<ShortcutStatus, String> {
    Ok(*state
        .shortcut_status
        .lock()
        .unwrap_or_else(|e| e.into_inner()))
}

#[tauri::command]
pub fn window_set_pinned(app: AppHandle, pinned: bool) -> Result<(), String> {
    let window = app
        .get_webview_window("main")
        .ok_or("No se encontró la ventana principal.")?;
    window
        .set_always_on_top(pinned)
        .map_err(|e| format!("No se pudo fijar la ventana: {e}"))
}

#[tauri::command]
pub async fn dialog_pick_folder(app: AppHandle) -> Result<Option<String>, String> {
    let picked =
        tauri::async_runtime::spawn_blocking(move || app.dialog().file().blocking_pick_folder())
            .await
            .map_err(|_| "No se pudo abrir el selector de carpetas.".to_string())?;
    Ok(picked.map(|p| p.to_string()))
}

/// Opens plain Edge on the dedicated profile so the user can sign in by hand (S19).
/// Farrx never sees passwords: the window has no automation attached.
#[tauri::command]
pub async fn browser_open_login(
    state: State<'_, AppState>,
    url: Option<String>,
) -> Result<(), String> {
    if url.as_ref().is_some_and(|u| u.chars().count() > 2000) {
        return Err("La dirección es demasiado larga (máximo 2000 caracteres).".into());
    }
    state
        .browser
        .open_login(url)
        .await
        .map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- connectors (S20)
// Only the user (through the UI) manages connectors: none of these is an agent tool.

#[tauri::command]
pub fn connectors_list(state: State<'_, AppState>) -> Result<Vec<ConnectorView>, String> {
    state.connectors.list()
}

#[tauri::command]
pub async fn connectors_save(
    state: State<'_, AppState>,
    input: Value,
) -> Result<ConnectorView, String> {
    let input: ConnectorInput = serde_json::from_value(input).map_err(|_| {
        "Conector no válido: hay un campo desconocido o con un tipo incorrecto.".to_string()
    })?;
    state.connectors.save(input).await
}

#[tauri::command]
pub async fn connectors_remove(state: State<'_, AppState>, id: String) -> Result<(), String> {
    validate_uuid(&id)?;
    state.connectors.remove(&id).await
}

/// Write-only: stores (or, when empty, clears) a credential; it is never returned.
#[tauri::command]
pub async fn connectors_set_secret(
    state: State<'_, AppState>,
    id: String,
    name: String,
    value: String,
) -> Result<ConnectorView, String> {
    validate_uuid(&id)?;
    validate_secret_name(&name)?;
    state.connectors.set_secret(&id, &name, &value).await
}

#[tauri::command]
pub async fn connectors_test(
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<ToolView>, String> {
    validate_uuid(&id)?;
    state.connectors.test(&id).await
}

#[tauri::command]
pub fn connectors_set_tool_level(
    state: State<'_, AppState>,
    id: String,
    tool: String,
    level: RiskLevel,
) -> Result<ConnectorView, String> {
    validate_uuid(&id)?;
    validate_tool_name(&tool)?;
    state.connectors.set_tool_level(&id, &tool, level)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_list_matches_the_ts_contract() {
        let ts = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../src/shared/commands.ts"
        ))
        .unwrap();
        let block = ts
            .split("COMMAND_NAMES")
            .nth(1)
            .expect("COMMAND_NAMES in contract");
        for name in COMMANDS {
            assert!(
                block.contains(&format!("'{name}'")),
                "{name} missing from commands.ts"
            );
        }
        assert_eq!(block.matches("  '").count(), COMMANDS.len());
    }
}
