// Tauri isolation pattern hook (S10).
// Every IPC message from the webview passes through here before reaching the Rust core.
// Only the 54 Farrx commands and the core event listen/unlisten calls are forwarded;
// anything else is rejected, even if a capability would allow it.
(function () {
  'use strict';

  var ALLOWED = Object.freeze([
    'chat_send',
    'chat_list_conversations',
    'chat_get_messages',
    'chat_delete_conversation',
    'agent_stop',
    'confirm_respond',
    'audit_list',
    'egress_list',
    'settings_get',
    'settings_update',
    'secrets_status',
    'secrets_set_api_key',
    'secrets_clear_api_key',
    'llm_providers',
    'llm_key_status',
    'llm_set_key',
    'llm_clear_key',
    'llm_list_models',
    'llm_test',
    'llm_price',
    'app_shortcut_status',
    'window_set_pinned',
    'dialog_pick_folder',
    'browser_open_login',
    'web_accounts_list',
    'web_accounts_add',
    'web_accounts_remove',
    'web_accounts_open_login',
    'web_accounts_verify',
    'web_accounts_allow_domain',
    'connectors_list',
    'connectors_save',
    'connectors_remove',
    'connectors_set_secret',
    'connectors_test',
    'connectors_set_tool_level',
    'routines_list',
    'routines_save',
    'routines_delete',
    'routines_set_enabled',
    'routines_run_now',
    'routines_history',
    'memory_list',
    'memory_save',
    'memory_delete',
    'voice_status',
    'voice_download_model',
    'voice_cancel_download',
    'voice_delete_model',
    'voice_transcribe',
    'updates_status',
    'updates_set_auto_check',
    'updates_check',
    'updates_install',
    'plugin:event|listen',
    'plugin:event|unlisten',
  ]);

  window.__TAURI_ISOLATION_HOOK__ = function (payload) {
    var cmd = payload && typeof payload.cmd === 'string' ? payload.cmd : '';
    if (ALLOWED.indexOf(cmd) === -1) {
      throw new Error('Comando no permitido: ' + cmd);
    }
    return payload;
  };
})();
