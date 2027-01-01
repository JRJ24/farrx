/**
 * Domain types shared by main, preload and renderer.
 * Keep this file free of Node or DOM imports.
 */

/** Risk level of a tool. The PolicyEngine decides from it, never the model. */
export type RiskLevel = 'read' | 'modify' | 'dangerous' | 'blocked';

/** What the user configured for "modify" actions (S4). */
export type ModifyMode = 'confirm' | 'auto';

export type ThemeMode = 'system' | 'light' | 'dark';

export interface AllowedDomain {
  /** Host without scheme, e.g. "mail.google.com". Subdomains are included. */
  domain: string;
  /** When true only read-level tools may target it (e.g. WhatsApp Web). */
  readOnly: boolean;
}

/** USD per million tokens. */
export interface ModelPrice {
  inputPerMTok: number;
  outputPerMTok: number;
}

/** Where the price used for the spending limit came from. */
export type PriceSource = 'override' | 'live' | 'table' | 'default' | 'local';

export interface PriceView extends ModelPrice {
  source: PriceSource;
}

export interface Settings {
  /** Id of the AI provider preset (see `llm_providers`). */
  provider: string;
  model: string;
  /** Only used by the Personalizado provider. */
  baseUrl: string;
  /** Prices the user set per model; they win over every other source. */
  modelPrices: Record<string, ModelPrice>;
  maxSteps: number;
  maxCostUsd: number;
  modifyMode: ModifyMode;
  allowedFolders: string[];
  allowedApps: string[];
  allowedDomains: AllowedDomain[];
  /** Extra purchase/payment/banking domains the user blocks (added to the built-in list). */
  blockedDomains: string[];
  theme: ThemeMode;
  /** Ask before a screenshot is sent to the API (Phase 5 uses it). */
  confirmScreenshots: boolean;
  shortcuts: { toggleWindow: string; stopAll: string };
  /** Start with Windows, minimized in the tray, so routines run with the window closed. */
  startWithWindows: boolean;
  /** Send the dictated text at once (default off: it goes to the input for review). */
  voiceAutoSend: boolean;
  voiceShortcut: string;
}

export type PlanStepStatus = 'pending' | 'in_progress' | 'done' | 'failed';

export interface PlanStep {
  title: string;
  status: PlanStepStatus;
  note?: string;
}

export type TaskStatus =
  | 'running'
  | 'completed'
  | 'waiting_user'
  | 'stopped'
  | 'failed'
  | 'limit_reached';

export interface ConfirmationRequest {
  id: string;
  taskId: string;
  tool: string;
  /** Human readable exact action, e.g. "Mover archivo". */
  action: string;
  /** Exact destination(s) of the action. */
  target: string;
  level: RiskLevel;
  reason: string;
  /** Raw validated parameters, shown verbatim to the user. */
  details: string;
}

export type AuditDecision = 'allowed' | 'confirmed' | 'rejected' | 'denied' | 'n/a';

export interface AuditEntry {
  id: number;
  ts: string;
  taskId: string | null;
  kind: string;
  tool: string | null;
  action: string;
  target: string | null;
  decision: AuditDecision;
  outcome: string | null;
  detail: string | null;
}

export interface EgressEntry {
  id: number;
  ts: string;
  taskId: string | null;
  provider: string;
  model: string;
  textBytes: number;
  imageCount: number;
  summary: string;
}

export interface ConversationSummary {
  id: string;
  title: string;
  createdAt: string;
  updatedAt: string;
}

export interface ChatMessageView {
  id: number;
  role: 'user' | 'assistant';
  text: string;
  createdAt: string;
}

/** Events streamed from main to the renderer while a task runs. */
export type AgentEvent =
  | { type: 'task-started'; taskId: string; conversationId: string }
  | { type: 'text-delta'; taskId: string; delta: string }
  | { type: 'plan'; taskId: string; steps: PlanStep[] }
  | { type: 'tool'; taskId: string; tool: string; action: string; target: string; status: 'running' | 'ok' | 'error' | 'denied' | 'rejected'; message?: string }
  | { type: 'confirm-request'; request: ConfirmationRequest }
  | { type: 'confirm-resolved'; id: string; approved: boolean }
  | { type: 'egress'; taskId: string; entry: Omit<EgressEntry, 'id'> }
  | { type: 'usage'; taskId: string; steps: number; costUsd: number }
  | { type: 'task-finished'; taskId: string; status: TaskStatus; message: string };

export interface SecretsStatus {
  apiKeyConfigured: boolean;
  encryptionAvailable: boolean;
}

export interface ProviderPreset {
  id: string;
  name: string;
  /** Empty for Anthropic (fixed) and Personalizado. */
  baseUrl: string;
  needsKey: boolean;
  /** Runs on this PC: nothing leaves it and it costs nothing. */
  local: boolean;
  docsUrl: string;
  suggestedModel: string;
}

/** Which providers have a key saved. The keys themselves are never returned. */
export interface LlmKeysStatus {
  encryptionAvailable: boolean;
  configured: Record<string, boolean>;
}

export interface ModelView {
  id: string;
  name: string | null;
  /** null = unknown. */
  vision: boolean | null;
  price: PriceView;
}

export interface LlmTestResult {
  /** The model called the dummy tool. */
  toolCalling: boolean;
  vision: boolean | null;
  message: string;
  price: PriceView;
}

export interface ShortcutStatus {
  toggleWindow: boolean;
  stopAll: boolean;
  voice: boolean;
}

export type VoiceModelState =
  | { state: 'not_installed' }
  | { state: 'downloading'; received: number; total: number }
  | { state: 'ready'; sizeBytes: number }
  | { state: 'error'; message: string };

export interface VoiceStatus {
  model: VoiceModelState;
  /** What a download would transfer now (0 when ready). */
  sizeToDownloadBytes: number;
}

export interface VoiceProgress {
  received: number;
  total: number;
}

export type ConnectorKind = 'stdio' | 'http';

/** What the UI sends to add or update a connector. It NEVER carries secret values. */
export interface ConnectorEnvInput {
  name: string;
  /** Empty for secrets. */
  value: string;
  secret: boolean;
}

export interface ConnectorInput {
  /** Omitted when adding. */
  id?: string;
  name: string;
  kind: ConnectorKind;
  command?: string;
  args: string[];
  env: ConnectorEnvInput[];
  url?: string;
  enabled: boolean;
}

export interface ConnectorEnvView extends ConnectorEnvInput {
  /** Secrets only: a value is stored ("configurada"). The value is never returned. */
  configured: boolean;
}

export interface ConnectorToolView {
  /** Name on the server. */
  name: string;
  /** Name the agent sees: mcp_<connector>_<tool>. */
  agentName: string;
  description: string;
  /** The level the USER chose (default dangerous). */
  level: RiskLevel;
  /** Server annotations: a suggestion only, the server is untrusted. */
  readOnlyHint: boolean | null;
  destructiveHint: boolean | null;
  openWorldHint: boolean | null;
}

export interface ConnectorView {
  id: string;
  name: string;
  slug: string;
  kind: ConnectorKind;
  command: string | null;
  args: string[];
  env: ConnectorEnvView[];
  url: string | null;
  enabled: boolean;
  /** HTTP only: a bearer key is stored. */
  apiKeyConfigured: boolean;
  connected: boolean;
  lastError: string | null;
  tools: ConnectorToolView[];
}

// ---------------------------------------------------------------- routines (S23)

/**
 * When a routine runs, in the local time of this PC. Days: 1 = lunes … 7 = domingo.
 * `at` is `YYYY-MM-DDTHH:MM`; `time` is `HH:MM`; `minutes` is at least 15.
 */
export type Schedule =
  | { kind: 'once'; at: string }
  | { kind: 'daily'; time: string }
  | { kind: 'weekly'; days: number[]; time: string }
  | { kind: 'interval'; minutes: number };

/** Statuses stored by Rust: en_curso, completada, fallida, detenida, limite, esperando, perdida. */
export interface Routine {
  id: string;
  name: string;
  instruction: string;
  schedule: Schedule;
  enabled: boolean;
  createdAt: string;
  updatedAt: string;
  /** Local time `YYYY-MM-DDTHH:MM:SS` (no offset). */
  lastRunAt: string | null;
  lastStatus: string | null;
  nextRunAt: string | null;
}

export interface RoutineInput {
  id?: string;
  name: string;
  instruction: string;
  schedule: Schedule;
  enabled: boolean;
}

export interface RoutineRun {
  id: number;
  routineId: string;
  startedAt: string;
  finishedAt: string | null;
  status: string;
  taskId: string | null;
  summary: string | null;
}

/** `started`: running now. `queued`: another task is running; it starts when its turn comes. */
export interface RunNowResult {
  state: 'started' | 'queued';
}

// ------------------------------------------------------------------ memory (S24)

export interface MemoryItem {
  id: number;
  text: string;
  source: 'user' | 'agent';
  createdAt: string;
  updatedAt: string;
}

// ------------------------------------------------------------------ updates (S27)

export interface UpdateInfo {
  available: boolean;
  version: string | null;
  notes: string | null;
  date: string | null;
}

export interface UpdateStatus {
  currentVersion: string;
  /** False while the endpoint is the OWNER/REPO placeholder or the public key is missing. */
  configured: boolean;
  autoCheck: boolean;
  /** Found by the last check and still waiting for the user's decision. */
  pending: UpdateInfo | null;
}

export interface UpdateProgress {
  phase: 'downloading' | 'installing' | 'done';
  received: number;
  total: number | null;
}

// ------------------------------------------------------------------ web accounts (S19, S29)

export type WebAccountKind = 'gmail' | 'drive' | 'asana' | 'whatsapp' | 'custom';
export type WebAccountStatus = 'unverified' | 'connected' | 'no_session' | 'error';

/** What the Conectores screen shows per account: never cookies or page content (S9). */
export interface WebAccountView {
  id: string;
  name: string;
  kind: WebAccountKind;
  url: string;
  domain: string;
  builtin: boolean;
  /** WhatsApp Web is always read-only. */
  readOnlyFixed: boolean;
  allowed: boolean;
  allowedReadOnly: boolean | null;
  status: WebAccountStatus;
  /** For `error`: why the check failed. */
  detail: string | null;
  checkedAt: string | null;
}

export interface WebAccountInput {
  name: string;
  url: string;
  readOnly: boolean;
}
