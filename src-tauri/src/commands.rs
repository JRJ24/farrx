//! The 54 Tauri commands (contract: `src/shared/commands.ts`). Each one validates
//! its input and returns `Result<T, String>` with a Spanish message on error.

use std::sync::{Arc, Mutex};

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter as _, Manager, State};
use tauri_plugin_dialog::DialogExt;

use crate::agent::AgentRunner;
use crate::browser::BrowserBridge;
use crate::confirm::ConfirmationBroker;
use crate::connectors::{ConnectorInput, ConnectorManager, ConnectorView, ToolView};
use crate::llm::configured::{ConfiguredProvider, ModelView, PriceView, TestResult};
use crate::llm::presets::{self, PresetView};
use crate::routines::scheduler::RunNowResult;
use crate::routines::{RoutineInput, RoutineService, Scheduler};
use crate::secrets::SecretStore;
use crate::shortcuts;
use crate::storage::{AuditRepo, ConversationsRepo, MemoryRepo, SettingsRepo};
use crate::types::*;
use crate::updater::{UpdateInfo, UpdateStatus, UpdaterState};
use crate::validation::*;
use crate::voice::service::{VoiceProgress, VoiceService, VoiceStatus, PROGRESS_EVENT};
use crate::web_accounts::{AccountView, AddInput, WebAccounts};

pub const COMMANDS: [&str; 54] = [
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
    "llm_providers",
    "llm_key_status",
    "llm_set_key",
    "llm_clear_key",
    "llm_list_models",
    "llm_test",
    "llm_price",
    "app_shortcut_status",
    "window_set_pinned",
    "dialog_pick_folder",
    "browser_open_login",
    "web_accounts_list",
    "web_accounts_add",
    "web_accounts_remove",
    "web_accounts_open_login",
    "web_accounts_verify",
    "web_accounts_allow_domain",
    "connectors_list",
    "connectors_save",
    "connectors_remove",
    "connectors_set_secret",
    "connectors_test",
    "connectors_set_tool_level",
    "routines_list",
    "routines_save",
    "routines_delete",
    "routines_set_enabled",
    "routines_run_now",
    "routines_history",
    "memory_list",
    "memory_save",
    "memory_delete",
    "voice_status",
    "voice_download_model",
    "voice_cancel_download",
    "voice_delete_model",
    "voice_transcribe",
    "updates_status",
    "updates_set_auto_check",
    "updates_check",
    "updates_install",
];

pub struct AppState {
    pub runner: Arc<AgentRunner>,
    pub broker: Arc<ConfirmationBroker>,
    pub settings: SettingsRepo,
    pub audit: AuditRepo,
    pub conversations: ConversationsRepo,
    pub secrets: Arc<SecretStore>,
    pub llm: Arc<ConfiguredProvider>,
    pub browser: Arc<BrowserBridge>,
    pub connectors: Arc<ConnectorManager>,
    pub web_accounts: Arc<WebAccounts>,
    pub routines: RoutineService,
    pub scheduler: Arc<Scheduler>,
    pub memories: MemoryRepo,
    pub voice: Arc<VoiceService>,
    pub shortcut_status: Mutex<ShortcutStatus>,
}

impl AppState {
    /// The kill switch (S12): drops the routines that are waiting, stops the running task
    /// (chat or routine) and kills the browser. Same for the button, the shortcut and the tray.
    pub fn stop_everything(&self) {
        self.scheduler.clear_queue();
        self.runner.stop();
        self.browser.kill();
        self.voice.stop();
    }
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
    state.stop_everything();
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
    if state.runner.is_running() && changes_model_target(&before, &patch) {
        return Err(
            "No se puede cambiar el proveedor ni el modelo mientras hay una tarea en curso. Espera a que termine o pulsa Detener."
                .into(),
        );
    }
    let updated = state.settings.update(patch).map_err(|e| e.to_string())?;
    if updated.start_with_windows != before.start_with_windows {
        // The system entry must follow the setting; if it cannot, the setting goes back.
        if let Err(e) = crate::apply_autostart(&app, updated.start_with_windows) {
            let _ = state
                .settings
                .update(serde_json::json!({"startWithWindows": before.start_with_windows}));
            return Err(e);
        }
    }
    if updated.shortcuts != before.shortcuts || updated.voice_shortcut != before.voice_shortcut {
        let status = shortcuts::register_shortcuts(&app, &updated);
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
pub fn llm_providers() -> Result<Vec<PresetView>, String> {
    Ok(presets::views())
}

#[tauri::command]
pub fn llm_key_status(state: State<'_, AppState>) -> Result<LlmKeysStatus, String> {
    Ok(state.secrets.llm_keys_status())
}

/// Write-only: the key is validated, encrypted and never returned.
#[tauri::command]
pub fn llm_set_key(
    state: State<'_, AppState>,
    provider: String,
    key: String,
) -> Result<LlmKeysStatus, String> {
    let provider = validate_provider_id(&provider)?;
    let key = validate_llm_key(&key)?;
    state.secrets.set_llm_key(&provider, &key)?;
    Ok(state.secrets.llm_keys_status())
}

#[tauri::command]
pub fn llm_clear_key(
    state: State<'_, AppState>,
    provider: String,
) -> Result<LlmKeysStatus, String> {
    let provider = validate_provider_id(&provider)?;
    state.secrets.clear_llm_key(&provider)?;
    Ok(state.secrets.llm_keys_status())
}

/// `base_url` is only read for Personalizado (validated: https, or http on localhost).
#[tauri::command]
pub async fn llm_list_models(
    state: State<'_, AppState>,
    provider: String,
    base_url: Option<String>,
) -> Result<Vec<ModelView>, String> {
    let provider = validate_provider_id(&provider)?;
    state.llm.list_models(&provider, base_url.as_deref()).await
}

#[tauri::command]
pub async fn llm_test(
    state: State<'_, AppState>,
    provider: String,
    model: String,
    base_url: Option<String>,
) -> Result<TestResult, String> {
    let provider = validate_provider_id(&provider)?;
    let model = validate_model_name(&model)?;
    state.llm.test(&provider, &model, base_url.as_deref()).await
}

/// The price the spending limit uses for `model` (with the user's saved price, if any).
#[tauri::command]
pub fn llm_price(
    state: State<'_, AppState>,
    provider: String,
    model: String,
) -> Result<PriceView, String> {
    let provider = validate_provider_id(&provider)?;
    let model = validate_model_name(&model)?;
    Ok(state.llm.price_info_for(&provider, &model))
}

/// True when `patch` would change what the next LLM call goes to.
pub(crate) fn changes_model_target(current: &Settings, patch: &Value) -> bool {
    let Some(obj) = patch.as_object() else {
        return false;
    };
    let now = serde_json::to_value(current).unwrap_or(Value::Null);
    ["provider", "model", "baseUrl"]
        .iter()
        .any(|k| obj.get(*k).is_some_and(|v| now.get(*k) != Some(v)))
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

// ---------------------------------------------------------------- web accounts (S19, S29)
// Cuentas web of the Conectores screen. Only the user manages them: none is an agent tool.

/// The login window was closed: payload = ids of the services opened in it (to verify them).
pub const WEB_ACCOUNTS_LOGIN_CLOSED_EVENT: &str = "web-accounts-login-closed";

#[tauri::command]
pub fn web_accounts_list(state: State<'_, AppState>) -> Result<Vec<AccountView>, String> {
    state.web_accounts.list()
}

#[tauri::command]
pub fn web_accounts_add(state: State<'_, AppState>, input: Value) -> Result<AccountView, String> {
    let input: AddInput = serde_json::from_value(input).map_err(|_| {
        "Sitio no válido: hay un campo desconocido o con un tipo incorrecto.".to_string()
    })?;
    state.web_accounts.add(input)
}

#[tauri::command]
pub fn web_accounts_remove(
    state: State<'_, AppState>,
    id: String,
    remove_domain: bool,
) -> Result<(), String> {
    state.web_accounts.remove(&id, remove_domain)
}

/// Opens plain Edge at the service URL (no automation: Farrx never sees passwords). When the
/// user closes that window the event `web-accounts-login-closed` tells the screen to verify.
#[tauri::command]
pub async fn web_accounts_open_login(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    state.web_accounts.open_login(&id).await?;
    let svc = state.web_accounts.clone();
    tauri::async_runtime::spawn(async move {
        let ids = svc.watch_login().await;
        if !ids.is_empty() {
            let _ = app.emit(WEB_ACCOUNTS_LOGIN_CLOSED_EVENT, ids);
        }
    });
    Ok(())
}

#[tauri::command]
pub async fn web_accounts_verify(
    state: State<'_, AppState>,
    id: String,
) -> Result<AccountView, String> {
    let running = state.runner.is_running();
    state.web_accounts.verify(&id, running).await
}

#[tauri::command]
pub fn web_accounts_allow_domain(
    state: State<'_, AppState>,
    id: String,
    read_only: bool,
) -> Result<AccountView, String> {
    state.web_accounts.allow_domain(&id, read_only)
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

// ---------------------------------------------------------------- routines (S23)
// Only the user manages routines (the agent can only create and list them).

#[tauri::command]
pub fn routines_list(state: State<'_, AppState>) -> Result<Vec<Routine>, String> {
    state.routines.list()
}

/// Create (no id) or edit (id). Validated in Rust, including the schedule.
#[tauri::command]
pub fn routines_save(state: State<'_, AppState>, input: Value) -> Result<Routine, String> {
    let input: RoutineInput = serde_json::from_value(input).map_err(|_| {
        "Rutina no válida: hay un campo desconocido, falta alguno o tiene un tipo incorrecto."
            .to_string()
    })?;
    state.routines.save(input)
}

#[tauri::command]
pub fn routines_delete(state: State<'_, AppState>, id: String) -> Result<(), String> {
    validate_uuid(&id)?;
    state.routines.delete(&id)
}

#[tauri::command]
pub fn routines_set_enabled(
    state: State<'_, AppState>,
    id: String,
    enabled: bool,
) -> Result<Routine, String> {
    validate_uuid(&id)?;
    state.routines.set_enabled(&id, enabled)
}

/// Async because starting a task needs the runtime.
#[tauri::command]
pub async fn routines_run_now(
    state: State<'_, AppState>,
    id: String,
) -> Result<RunNowResult, String> {
    validate_uuid(&id)?;
    state.scheduler.run_now(&id)
}

#[tauri::command]
pub fn routines_history(
    state: State<'_, AppState>,
    id: String,
    limit: i64,
) -> Result<Vec<RoutineRun>, String> {
    validate_uuid(&id)?;
    validate_history_limit(limit)?;
    state.routines.history(&id, limit)
}

// ------------------------------------------------------------------ memory (S24)

#[tauri::command]
pub fn memory_list(state: State<'_, AppState>) -> Result<Vec<MemoryItem>, String> {
    state.memories.list().map_err(|e| e.to_string())
}

/// Adds a memory (no id) or edits one (id). Passwords, keys and card numbers are refused.
#[tauri::command]
pub fn memory_save(
    state: State<'_, AppState>,
    id: Option<i64>,
    text: String,
) -> Result<MemoryItem, String> {
    match id {
        Some(id) => {
            validate_memory_id(id)?;
            state.memories.update(id, &text)
        }
        None => state.memories.add(&text, MemorySource::User),
    }
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn memory_delete(state: State<'_, AppState>, id: i64) -> Result<(), String> {
    validate_memory_id(id)?;
    if state.memories.delete(id).map_err(|e| e.to_string())? {
        Ok(())
    } else {
        Err("Esa memoria no existe.".into())
    }
}

// -------------------------------------------------------------------- voice (S25)
// Audio and model stay on this PC. The only network access is the model download.

#[tauri::command]
pub async fn voice_status(state: State<'_, AppState>) -> Result<VoiceStatus, String> {
    Ok(state.voice.status().await)
}

/// Call only after the user accepted the consent dialog. Progress: event `voice-progress`.
#[tauri::command]
pub async fn voice_download_model(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let voice = state.voice.clone();
    voice
        .download(move |p: VoiceProgress| {
            let _ = app.emit_to("main", PROGRESS_EVENT, p);
        })
        .await
}

#[tauri::command]
pub fn voice_cancel_download(state: State<'_, AppState>) -> Result<(), String> {
    state.voice.cancel_download();
    Ok(())
}

#[tauri::command]
pub fn voice_delete_model(state: State<'_, AppState>) -> Result<(), String> {
    state.voice.delete_model()
}

/// `audio`: base64 of a 16-bit PCM WAV (max 4 MB). Returns the text; it is never sent
/// anywhere until the user sends the message.
#[tauri::command]
pub async fn voice_transcribe(state: State<'_, AppState>, audio: String) -> Result<String, String> {
    let voice = state.voice.clone();
    voice.transcribe(&audio).await
}

// ---------- updates (S27) ----------
// Check and install run in Rust: the webview gets no updater or process permission.

#[tauri::command]
pub fn updates_status(
    app: AppHandle,
    state: State<'_, UpdaterState>,
) -> Result<UpdateStatus, String> {
    Ok(state.status(&app))
}

#[tauri::command]
pub fn updates_set_auto_check(state: State<'_, UpdaterState>, enabled: bool) -> Result<(), String> {
    state.set_auto_check(enabled)
}

#[tauri::command]
pub async fn updates_check(
    app: AppHandle,
    state: State<'_, UpdaterState>,
) -> Result<UpdateInfo, String> {
    state.check(&app).await
}

/// Only after the user accepted that exact `version`. Progress: event `updates-progress`.
#[tauri::command]
pub async fn updates_install(
    app: AppHandle,
    state: State<'_, UpdaterState>,
    version: String,
) -> Result<(), String> {
    state.install(&app, &version).await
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

    #[test]
    fn only_changes_to_provider_model_or_base_url_are_blocked_during_a_task() {
        use serde_json::json;
        let s = crate::storage::settings::default_settings();
        assert!(changes_model_target(&s, &json!({"provider": "openai"})));
        assert!(changes_model_target(&s, &json!({"model": "otro"})));
        assert!(changes_model_target(
            &s,
            &json!({"baseUrl": "https://x.example/v1"})
        ));
        // Re-sending the same values (the form always does) is not a change.
        assert!(!changes_model_target(
            &s,
            &json!({"provider": "anthropic", "model": s.model, "baseUrl": "", "maxSteps": 5})
        ));
        assert!(!changes_model_target(&s, &json!({"maxSteps": 5})));
        assert!(!changes_model_target(&s, &json!("x")));
    }
}
