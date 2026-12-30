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

export interface Settings {
  model: string;
  maxSteps: number;
  maxCostUsd: number;
  modifyMode: ModifyMode;
  allowedFolders: string[];
  allowedApps: string[];
  allowedDomains: AllowedDomain[];
  theme: ThemeMode;
  /** Ask before a screenshot is sent to the API (Phase 5 uses it). */
  confirmScreenshots: boolean;
  shortcuts: { toggleWindow: string; stopAll: string };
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

export interface ShortcutStatus {
  toggleWindow: boolean;
  stopAll: boolean;
}
