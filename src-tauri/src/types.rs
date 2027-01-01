//! DTOs shared with the UI. They mirror `src/shared/types.ts` exactly
//! (camelCase fields, `AgentEvent` tagged by `type` in kebab-case).

use serde::{Deserialize, Serialize};

/// Risk level of a tool. The PolicyEngine decides from it, never the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RiskLevel {
    Read,
    Modify,
    Dangerous,
    Blocked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModifyMode {
    Confirm,
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AllowedDomain {
    pub domain: String,
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Shortcuts {
    pub toggle_window: String,
    pub stop_all: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// Id of the AI provider preset (S28); `anthropic` for settings saved before v0.2.
    pub provider: String,
    pub model: String,
    /// Only for the `custom` provider: the OpenAI-compatible base URL.
    pub base_url: String,
    /// Prices the user set per model (USD per million tokens); they win over every other source.
    pub model_prices: std::collections::BTreeMap<String, crate::llm::pricing::Price>,
    pub max_steps: i64,
    pub max_cost_usd: f64,
    pub modify_mode: ModifyMode,
    pub allowed_folders: Vec<String>,
    pub allowed_apps: Vec<String>,
    pub allowed_domains: Vec<AllowedDomain>,
    /// Extra purchase/payment/banking domains the user blocks; added to the built-in list.
    pub blocked_domains: Vec<String>,
    pub theme: ThemeMode,
    pub confirm_screenshots: bool,
    pub shortcuts: Shortcuts,
    /// Start Farrx with Windows, minimized in the tray, so routines run with the window closed (S23).
    pub start_with_windows: bool,
    /// Send the dictated text at once. Off by default: the text goes to the input for review (S25).
    pub voice_auto_send: bool,
    /// Global shortcut that starts/stops dictation.
    pub voice_shortcut: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanStepStatus {
    Pending,
    InProgress,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanStep {
    pub title: String,
    pub status: PlanStepStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Running,
    Completed,
    WaitingUser,
    Stopped,
    Failed,
    LimitReached,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmationRequest {
    pub id: String,
    pub task_id: String,
    pub tool: String,
    pub action: String,
    pub target: String,
    pub level: RiskLevel,
    pub reason: String,
    pub details: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AuditDecision {
    Allowed,
    Confirmed,
    Rejected,
    Denied,
    #[serde(rename = "n/a")]
    NotApplicable,
}

impl AuditDecision {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Allowed => "allowed",
            Self::Confirmed => "confirmed",
            Self::Rejected => "rejected",
            Self::Denied => "denied",
            Self::NotApplicable => "n/a",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "allowed" => Self::Allowed,
            "confirmed" => Self::Confirmed,
            "rejected" => Self::Rejected,
            "denied" => Self::Denied,
            _ => Self::NotApplicable,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditEntry {
    pub id: i64,
    pub ts: String,
    pub task_id: Option<String>,
    pub kind: String,
    pub tool: Option<String>,
    pub action: String,
    pub target: Option<String>,
    pub decision: AuditDecision,
    pub outcome: Option<String>,
    pub detail: Option<String>,
}

/// An egress record before it gets a database id (`Omit<EgressEntry, 'id'>`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewEgress {
    pub ts: String,
    pub task_id: Option<String>,
    pub provider: String,
    pub model: String,
    pub text_bytes: i64,
    pub image_count: i64,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EgressEntry {
    pub id: i64,
    pub ts: String,
    pub task_id: Option<String>,
    pub provider: String,
    pub model: String,
    pub text_bytes: i64,
    pub image_count: i64,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationSummary {
    pub id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChatRole {
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatMessageView {
    pub id: i64,
    pub role: ChatRole,
    pub text: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ToolEventStatus {
    Running,
    Ok,
    Error,
    Denied,
    Rejected,
}

/// Events streamed to the UI while a task runs (channel `agent-event`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum AgentEvent {
    TaskStarted {
        task_id: String,
        conversation_id: String,
    },
    TextDelta {
        task_id: String,
        delta: String,
    },
    Plan {
        task_id: String,
        steps: Vec<PlanStep>,
    },
    Tool {
        task_id: String,
        tool: String,
        action: String,
        target: String,
        status: ToolEventStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    ConfirmRequest {
        request: ConfirmationRequest,
    },
    ConfirmResolved {
        id: String,
        approved: bool,
    },
    Egress {
        task_id: String,
        entry: NewEgress,
    },
    Usage {
        task_id: String,
        steps: i64,
        cost_usd: f64,
    },
    TaskFinished {
        task_id: String,
        status: TaskStatus,
        message: String,
    },
}

/// A saved routine (S23). Timestamps are local wall-clock `YYYY-MM-DDTHH:MM:SS` without offset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Routine {
    pub id: String,
    pub name: String,
    pub instruction: String,
    pub schedule: crate::routines::Schedule,
    pub enabled: bool,
    pub created_at: String,
    pub updated_at: String,
    pub last_run_at: Option<String>,
    /// en_curso, completada, fallida, detenida, limite, esperando or perdida.
    pub last_status: Option<String>,
    pub next_run_at: Option<String>,
}

/// One entry of a routine's history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutineRun {
    pub id: i64,
    pub routine_id: String,
    pub started_at: String,
    pub finished_at: Option<String>,
    pub status: String,
    pub task_id: Option<String>,
    pub summary: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemorySource {
    User,
    Agent,
}

impl MemorySource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Agent => "agent",
        }
    }
}

/// A local preference the user can see, edit and delete (S24).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryItem {
    pub id: i64,
    pub text: String,
    pub source: MemorySource,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretsStatus {
    pub api_key_configured: bool,
    pub encryption_available: bool,
}

/// Which AI providers have a key saved (S9, S28). The keys themselves never leave Rust.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmKeysStatus {
    pub encryption_available: bool,
    pub configured: std::collections::BTreeMap<String, bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutStatus {
    pub toggle_window: bool,
    pub stop_all: bool,
    pub voice: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn agent_event_matches_the_ts_union() {
        let ev = AgentEvent::TaskFinished {
            task_id: "t".into(),
            status: TaskStatus::LimitReached,
            message: "m".into(),
        };
        assert_eq!(
            serde_json::to_value(ev).unwrap(),
            json!({"type":"task-finished","taskId":"t","status":"limit_reached","message":"m"})
        );
        let ev = AgentEvent::ConfirmResolved {
            id: "i".into(),
            approved: true,
        };
        assert_eq!(
            serde_json::to_value(ev).unwrap(),
            json!({"type":"confirm-resolved","id":"i","approved":true})
        );
        let ev = AgentEvent::Usage {
            task_id: "t".into(),
            steps: 2,
            cost_usd: 0.5,
        };
        assert_eq!(
            serde_json::to_value(ev).unwrap(),
            json!({"type":"usage","taskId":"t","steps":2,"costUsd":0.5})
        );
        let ev = AgentEvent::Tool {
            task_id: "t".into(),
            tool: "x".into(),
            action: "a".into(),
            target: "g".into(),
            status: ToolEventStatus::Denied,
            message: None,
        };
        assert_eq!(
            serde_json::to_value(ev).unwrap(),
            json!({"type":"tool","taskId":"t","tool":"x","action":"a","target":"g","status":"denied"})
        );
    }

    #[test]
    fn dto_field_names_are_camel_case() {
        let s = serde_json::to_value(AuditEntry {
            id: 1,
            ts: "x".into(),
            task_id: None,
            kind: "k".into(),
            tool: None,
            action: "a".into(),
            target: None,
            decision: AuditDecision::NotApplicable,
            outcome: None,
            detail: None,
        })
        .unwrap();
        assert_eq!(s["taskId"], json!(null));
        assert_eq!(s["decision"], json!("n/a"));
        let st = serde_json::to_value(SecretsStatus {
            api_key_configured: true,
            encryption_available: false,
        })
        .unwrap();
        assert_eq!(
            st,
            json!({"apiKeyConfigured":true,"encryptionAvailable":false})
        );
        let step = serde_json::to_value(PlanStep {
            title: "a".into(),
            status: PlanStepStatus::InProgress,
            note: None,
        })
        .unwrap();
        assert_eq!(step, json!({"title":"a","status":"in_progress"}));
    }
}
