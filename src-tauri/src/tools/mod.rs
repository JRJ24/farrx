//! Tool abstraction. Every tool declares its level, category and *all* its targets
//! so the PolicyEngine (not the model) decides whether it may run.

pub mod agent_tools;
pub mod fs;
pub mod memory_tools;
pub mod registry;
pub mod routine_tools;
pub mod screen;
pub mod system;
pub mod ui;
pub mod web;

use std::sync::{Arc, Mutex};

use futures_util::future::BoxFuture;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::emitter::Emitter;
use crate::policy::{Target, ToolCategory};
use crate::types::{AgentEvent, PlanStep, RiskLevel, Settings};

pub use registry::{ToolRegistry, ToolSource};

/// The visible plan of a task (S3). Changing it notifies the UI.
pub struct PlanHandle {
    task_id: String,
    steps: Mutex<Vec<PlanStep>>,
    emitter: Arc<dyn Emitter>,
}

impl PlanHandle {
    pub fn new(task_id: &str, emitter: Arc<dyn Emitter>) -> Self {
        Self {
            task_id: task_id.to_string(),
            steps: Mutex::new(Vec::new()),
            emitter,
        }
    }

    pub fn get(&self) -> Vec<PlanStep> {
        self.steps.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set(&self, steps: Vec<PlanStep>) {
        *self.steps.lock().unwrap_or_else(|e| e.into_inner()) = steps.clone();
        self.emitter.emit(AgentEvent::Plan {
            task_id: self.task_id.clone(),
            steps,
        });
    }
}

pub struct ToolCtx {
    pub task_id: String,
    pub cancel: CancellationToken,
    pub settings: Settings,
    pub plan: Arc<PlanHandle>,
    pub emitter: Arc<dyn Emitter>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    AskUser,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolResult {
    pub ok: bool,
    /// Text returned to the model.
    pub content: String,
    pub control: Option<Control>,
}

impl ToolResult {
    pub fn ok(content: impl Into<String>) -> Self {
        Self {
            ok: true,
            content: content.into(),
            control: None,
        }
    }
    pub fn err(content: impl Into<String>) -> Self {
        Self {
            ok: false,
            content: content.into(),
            control: None,
        }
    }
}

/// A validated tool call, ready for the policy check and (maybe) execution.
#[derive(Debug, Clone)]
pub struct Prepared {
    /// Normalized input (trimmed, validated).
    pub input: Value,
    /// Exact human-readable action, for confirmations and the audit log (S6).
    pub action: String,
    /// Exact human-readable destination.
    pub target: String,
    /// Every place the tool touches; checked against the allowlist (S7).
    pub targets: Vec<Target>,
    /// Text the purchase guard inspects for web/connector tools.
    pub action_text: Option<String>,
}

pub trait Tool: Send + Sync {
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    fn level(&self) -> RiskLevel;
    fn category(&self) -> ToolCategory;
    /// True if the output is external content (web, email, file text): marks the task as tainted (S8).
    fn untrusted_output(&self) -> bool;
    fn json_schema(&self) -> Value;
    /// Validates `input`; the error is a Spanish message returned to the model.
    fn prepare(&self, input: &Value) -> Result<Prepared, String>;
    fn execute<'a>(&'a self, prepared: &'a Prepared, ctx: &'a ToolCtx)
        -> BoxFuture<'a, ToolResult>;
}

/// Desktop notifications, injected so system tools stay testable (Phase 2).
pub trait Notifier: Send + Sync {
    fn notify(&self, title: &str, body: &str) -> Result<(), String>;
}
