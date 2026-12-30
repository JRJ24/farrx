/// Every command needs an explicit permission: the webview can call nothing else.
const COMMANDS: &[&str] = &[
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
];

fn main() {
    let attributes = tauri_build::Attributes::new()
        .app_manifest(tauri_build::AppManifest::new().commands(COMMANDS));
    tauri_build::try_build(attributes).expect("tauri-build failed");
}
