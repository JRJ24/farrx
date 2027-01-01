/**
 * CONTRACT between the React UI and the Rust core (Tauri commands).
 * Rust command names are snake_case; Tauri maps camelCase JS argument keys
 * to snake_case Rust parameters. Every command returns Result<T, String>:
 * on error the invoke() promise rejects with a Spanish, user-facing message.
 *
 * Rust serializes all DTOs with serde `rename_all = "camelCase"` so they match
 * src/shared/types.ts exactly. Agent events are emitted on the Tauri event
 * channel AGENT_EVENT with the AgentEvent union (serde tag = "type").
 */
import type {
  AuditEntry,
  ConnectorInput,
  ConnectorToolView,
  ConnectorView,
  MemoryItem,
  RiskLevel,
  Routine,
  RoutineInput,
  RoutineRun,
  RunNowResult,
  ChatMessageView,
  ConversationSummary,
  EgressEntry,
  LlmKeysStatus,
  LlmTestResult,
  ModelView,
  PriceView,
  ProviderPreset,
  SecretsStatus,
  Settings,
  ShortcutStatus,
  UpdateInfo,
  UpdateStatus,
  VoiceStatus,
  WebAccountInput,
  WebAccountView,
} from './types';

export const AGENT_EVENT = 'agent-event';
/** Download progress of the voice model: payload `VoiceProgress`. */
export const VOICE_PROGRESS_EVENT = 'voice-progress';
/** The voice shortcut was pressed: start or stop dictation (no payload). */
export const VOICE_TOGGLE_EVENT = 'voice-toggle';

/** The login window was closed: payload = ids (string[]) of the web accounts opened in it. */
export const WEB_ACCOUNTS_LOGIN_CLOSED_EVENT = 'web-accounts-login-closed';

/** Install progress of an update: payload `UpdateProgress`. */
export const UPDATE_PROGRESS_EVENT = 'updates-progress';

export interface Commands {
  chat_send: { args: { conversationId: string | null; text: string }; result: { taskId: string; conversationId: string } };
  chat_list_conversations: { args: Record<string, never>; result: ConversationSummary[] };
  chat_get_messages: { args: { conversationId: string }; result: ChatMessageView[] };
  chat_delete_conversation: { args: { conversationId: string }; result: null };
  agent_stop: { args: Record<string, never>; result: null };
  confirm_respond: { args: { id: string; approved: boolean }; result: null };
  audit_list: { args: { limit: number; offset: number }; result: AuditEntry[] };
  egress_list: { args: { limit: number; offset: number }; result: EgressEntry[] };
  settings_get: { args: Record<string, never>; result: Settings };
  /** Partial update; Rust validates the merged result and rejects unknown keys. */
  settings_update: { args: { patch: Partial<Settings> }; result: Settings };
  secrets_status: { args: Record<string, never>; result: SecretsStatus };
  secrets_set_api_key: { args: { apiKey: string }; result: SecretsStatus };
  secrets_clear_api_key: { args: Record<string, never>; result: SecretsStatus };
  /** The AI providers Farrx supports (presets). */
  llm_providers: { args: Record<string, never>; result: ProviderPreset[] };
  /** Which providers have a key. Keys are never returned. */
  llm_key_status: { args: Record<string, never>; result: LlmKeysStatus };
  /** Write-only. Stored encrypted, one key per provider. */
  llm_set_key: { args: { provider: string; key: string }; result: LlmKeysStatus };
  llm_clear_key: { args: { provider: string }; result: LlmKeysStatus };
  /** Lists the provider's models (with prices and image support when known). `baseUrl` only for Personalizado. */
  llm_list_models: { args: { provider: string; baseUrl?: string }; result: ModelView[] };
  /** Tiny request with a dummy tool: checks key, URL, model, tool calling and (if known) vision. */
  llm_test: { args: { provider: string; model: string; baseUrl?: string }; result: LlmTestResult };
  /** The price the spending limit uses for a model. */
  llm_price: { args: { provider: string; model: string }; result: PriceView };
  app_shortcut_status: { args: Record<string, never>; result: ShortcutStatus };
  window_set_pinned: { args: { pinned: boolean }; result: null };
  /** Native folder picker; null when cancelled. */
  dialog_pick_folder: { args: Record<string, never>; result: string | null };
  /** Opens plain Edge on the Farrx profile for manual sign-in (no automation). `url` defaults to Google accounts. */
  browser_open_login: { args: { url?: string }; result: null };
  web_accounts_list: { args: Record<string, never>; result: WebAccountView[] };
  /** Stores the site and allows its host with the chosen level in one step. */
  web_accounts_add: { args: { input: WebAccountInput }; result: WebAccountView };
  web_accounts_remove: { args: { id: string; removeDomain: boolean }; result: null };
  /** Opens Edge directly at the service; closing it emits WEB_ACCOUNTS_LOGIN_CLOSED_EVENT. */
  web_accounts_open_login: { args: { id: string }; result: null };
  web_accounts_verify: { args: { id: string }; result: WebAccountView };
  web_accounts_allow_domain: { args: { id: string; readOnly: boolean }; result: WebAccountView };
  /** Connectors the user added (MCP servers). Secret values are never returned. */
  connectors_list: { args: Record<string, never>; result: ConnectorView[] };
  /** Add (no id) or update (id) a connector. Validated in Rust; carries no secrets. */
  connectors_save: { args: { input: ConnectorInput }; result: ConnectorView };
  connectors_remove: { args: { id: string }; result: null };
  /** Write-only. `name` is "apiKey" (http) or the name of a secret env var (stdio). Empty value clears it. */
  connectors_set_secret: { args: { id: string; name: string; value: string }; result: ConnectorView };
  /** Connects and lists the tools with their current level. */
  connectors_test: { args: { id: string }; result: ConnectorToolView[] };
  /** `tool` is the name on the server. */
  connectors_set_tool_level: { args: { id: string; tool: string; level: RiskLevel }; result: ConnectorView };
  routines_list: { args: Record<string, never>; result: Routine[] };
  /** Create (no id) or edit (id). Rust validates the schedule (interval >= 15 min, future `once`). */
  routines_save: { args: { input: RoutineInput }; result: Routine };
  routines_delete: { args: { id: string }; result: null };
  routines_set_enabled: { args: { id: string; enabled: boolean }; result: Routine };
  /** Runs through the same agent, permissions and confirmations as a chat task. */
  routines_run_now: { args: { id: string }; result: RunNowResult };
  /** Newest first; `limit` is 1..100. */
  routines_history: { args: { id: string; limit: number }; result: RoutineRun[] };
  memory_list: { args: Record<string, never>; result: MemoryItem[] };
  /** Add (no id) or edit (id). Passwords, keys and card numbers are refused. */
  memory_save: { args: { id: number | null; text: string }; result: MemoryItem };
  memory_delete: { args: { id: number }; result: null };
  voice_status: { args: Record<string, never>; result: VoiceStatus };
  /** Only after the user accepted the consent dialog. Progress arrives on VOICE_PROGRESS_EVENT. */
  voice_download_model: { args: Record<string, never>; result: null };
  voice_cancel_download: { args: Record<string, never>; result: null };
  voice_delete_model: { args: Record<string, never>; result: null };
  /** `audio` is the base64 of a 16-bit PCM WAV (max 4 MB, up to 60 s). Returns the text; Stop cancels it. */
  voice_transcribe: { args: { audio: string }; result: string };
  /** Current version, whether the updater is configured, the startup-check preference and a waiting update. */
  updates_status: { args: Record<string, never>; result: UpdateStatus };
  updates_set_auto_check: { args: { enabled: boolean }; result: null };
  /** Rejects with a Spanish message when not configured, offline or nothing is published. */
  updates_check: { args: Record<string, never>; result: UpdateInfo };
  /** Only after the user accepted `version`. Verifies the signature; Windows restarts the app. Progress on UPDATE_PROGRESS_EVENT. */
  updates_install: { args: { version: string }; result: null };
}

export type CommandName = keyof Commands;
export const COMMAND_NAMES: readonly CommandName[] = [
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
];
