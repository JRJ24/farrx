//! Test doubles for the agent: scripted provider, configurable tools, harness.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde_json::{json, Value};
use tokio::sync::{mpsc, Notify};
use tokio_util::sync::CancellationToken;

use super::runner::{AgentRunner, RunnerDeps};
use crate::confirm::ConfirmationBroker;
use crate::emitter::{CollectingEmitter, Emitter};
use crate::llm::*;
use crate::policy::{Target, ToolCategory};
use crate::storage::{open_memory, AuditRepo, ConversationsRepo, MemoryRepo, SettingsRepo};
use crate::tools::{Prepared, Tool, ToolCtx, ToolRegistry, ToolResult};
use crate::types::{AgentEvent, ConfirmationRequest, RiskLevel, TaskStatus};

#[derive(Clone)]
pub enum Step {
    Reply {
        deltas: Vec<String>,
        content: Vec<LlmContentBlock>,
        stop: LlmStopReason,
        usage: LlmUsage,
    },
    /// Emits a delta, signals `started`, then waits until cancelled.
    Hang {
        delta: String,
    },
    Fail(LlmError),
}

pub fn text_step(t: &str) -> Step {
    Step::Reply {
        deltas: vec![t.to_string()],
        content: vec![LlmContentBlock::Text {
            text: t.to_string(),
        }],
        stop: LlmStopReason::EndTurn,
        usage: LlmUsage {
            input_tokens: 10,
            output_tokens: 5,
            ..Default::default()
        },
    }
}

pub fn tool_step(name: &str, input: Value) -> Step {
    tools_step(vec![(name, input)])
}

pub fn tools_step(calls: Vec<(&str, Value)>) -> Step {
    Step::Reply {
        deltas: vec![],
        content: calls
            .into_iter()
            .enumerate()
            .map(|(i, (n, input))| LlmContentBlock::ToolUse {
                id: format!("toolu_{i}"),
                name: n.to_string(),
                input,
            })
            .collect(),
        stop: LlmStopReason::ToolUse,
        usage: LlmUsage {
            input_tokens: 10,
            output_tokens: 5,
            ..Default::default()
        },
    }
}

pub fn with_usage(step: Step, usage: LlmUsage) -> Step {
    match step {
        Step::Reply {
            deltas,
            content,
            stop,
            ..
        } => Step::Reply {
            deltas,
            content,
            stop,
            usage,
        },
        other => other,
    }
}

pub struct FakeProvider {
    steps: Mutex<VecDeque<Step>>,
    repeat_last: bool,
    pub calls: AtomicUsize,
    pub requests: Mutex<Vec<LlmRequest>>,
    pub started: Arc<Notify>,
    /// What `supports_images` answers (None = unknown).
    pub vision: Mutex<Option<bool>>,
    pub local: std::sync::atomic::AtomicBool,
}

impl FakeProvider {
    pub fn new(steps: Vec<Step>) -> Arc<Self> {
        Arc::new(Self {
            steps: Mutex::new(steps.into()),
            repeat_last: false,
            calls: AtomicUsize::new(0),
            requests: Mutex::default(),
            started: Arc::new(Notify::new()),
            vision: Mutex::new(None),
            local: Default::default(),
        })
    }

    /// Answers with `step` forever.
    pub fn repeating(step: Step) -> Arc<Self> {
        Arc::new(Self {
            steps: Mutex::new(vec![step].into()),
            repeat_last: true,
            calls: AtomicUsize::new(0),
            requests: Mutex::default(),
            started: Arc::new(Notify::new()),
            vision: Mutex::new(None),
            local: Default::default(),
        })
    }

    pub fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    pub fn set_vision(&self, v: Option<bool>) {
        *self.vision.lock().unwrap() = v;
    }

    pub fn set_local(&self, v: bool) {
        self.local.store(v, Ordering::SeqCst);
    }
}

impl LlmProvider for FakeProvider {
    fn id(&self) -> &str {
        "fake"
    }

    fn is_local(&self) -> bool {
        self.local.load(Ordering::SeqCst)
    }

    fn supports_images(&self, _model: &str) -> Option<bool> {
        *self.vision.lock().unwrap()
    }

    fn stream<'a>(
        &'a self,
        request: &'a LlmRequest,
        on_text: TextHandler<'a>,
        _cancel: &'a CancellationToken,
    ) -> BoxFuture<'a, Result<LlmResponse, LlmError>> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.requests.lock().unwrap().push(request.clone());
            let step = {
                let mut q = self.steps.lock().unwrap();
                if self.repeat_last && q.len() == 1 {
                    q.front().cloned()
                } else {
                    q.pop_front()
                }
            };
            match step.expect("FakeProvider script exhausted") {
                Step::Reply {
                    deltas,
                    content,
                    stop,
                    usage,
                } => {
                    for d in deltas {
                        on_text(&d);
                    }
                    Ok(LlmResponse {
                        content,
                        stop_reason: stop,
                        usage,
                    })
                }
                Step::Hang { delta } => {
                    on_text(&delta);
                    self.started.notify_one();
                    // Deliberately ignores cancellation: the runner itself must stop promptly.
                    tokio::time::sleep(Duration::from_secs(60)).await;
                    Err(LlmError::fatal("timeout"))
                }
                Step::Fail(e) => Err(e),
            }
        })
    }
}

/// A configurable tool that counts its executions.
pub struct TestTool {
    pub name: &'static str,
    pub level: RiskLevel,
    pub category: ToolCategory,
    pub untrusted: bool,
    pub targets: Vec<Target>,
    pub result: ToolResult,
    /// Simulates the stop button being pressed while the tool runs.
    pub cancel_self: bool,
    /// Simulates a misbehaving tool that blocks and ignores its cancellation token.
    pub hang_ignoring_cancel: bool,
    /// Notified when execute() starts.
    pub started: Arc<tokio::sync::Notify>,
    pub runs: AtomicUsize,
}

impl TestTool {
    pub fn new(name: &'static str, level: RiskLevel) -> Self {
        Self {
            name,
            level,
            category: ToolCategory::Agent,
            untrusted: false,
            targets: vec![],
            result: ToolResult::ok("hecho"),
            cancel_self: false,
            hang_ignoring_cancel: false,
            started: Arc::new(tokio::sync::Notify::new()),
            runs: AtomicUsize::new(0),
        }
    }
    pub fn runs(&self) -> usize {
        self.runs.load(Ordering::SeqCst)
    }
}

impl Tool for TestTool {
    fn name(&self) -> &str {
        self.name
    }
    fn description(&self) -> &str {
        "herramienta de prueba"
    }
    fn level(&self) -> RiskLevel {
        self.level
    }
    fn category(&self) -> ToolCategory {
        self.category
    }
    fn untrusted_output(&self) -> bool {
        self.untrusted
    }
    fn json_schema(&self) -> Value {
        json!({"type": "object"})
    }
    fn prepare(&self, input: &Value) -> Result<Prepared, String> {
        if input.get("invalid").is_some() {
            return Err("Parámetros no válidos.".into());
        }
        Ok(Prepared {
            input: input.clone(),
            action: format!("Acción de {}", self.name),
            target: "destino de prueba".into(),
            targets: self.targets.clone(),
            action_text: None,
        })
    }
    fn execute<'a>(&'a self, _p: &'a Prepared, ctx: &'a ToolCtx) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            self.runs.fetch_add(1, Ordering::SeqCst);
            self.started.notify_one();
            if self.hang_ignoring_cancel {
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            }
            if self.cancel_self {
                ctx.cancel.cancel();
            }
            self.result.clone()
        })
    }
}

pub struct Harness {
    pub runner: Arc<AgentRunner>,
    pub emitter: Arc<CollectingEmitter>,
    pub audit: AuditRepo,
    pub settings: SettingsRepo,
    pub conversations: ConversationsRepo,
    pub memories: MemoryRepo,
    pub broker: Arc<ConfirmationBroker>,
    pub provider: Arc<FakeProvider>,
    confirm_rx: Mutex<Option<mpsc::UnboundedReceiver<ConfirmationRequest>>>,
}

impl Harness {
    pub fn new(provider: Arc<FakeProvider>, extra_tools: Vec<Arc<dyn Tool>>) -> Self {
        Self::with_confirm_timeout(provider, extra_tools, Duration::from_secs(30))
    }

    /// Like `new`, with a custom broker timeout (an unanswered confirmation is rejected after it).
    pub fn with_confirm_timeout(
        provider: Arc<FakeProvider>,
        extra_tools: Vec<Arc<dyn Tool>>,
        confirm_timeout: Duration,
    ) -> Self {
        Self::build(provider.clone(), provider, extra_tools, confirm_timeout)
    }

    /// Runs the real `provider` (e.g. an HTTP one against a local fake server); the harness's
    /// `provider` field is an unused fake.
    pub fn new_with_provider(
        provider: Arc<dyn LlmProvider>,
        extra_tools: Vec<Arc<dyn Tool>>,
    ) -> Self {
        Self::build(
            provider,
            FakeProvider::new(vec![]),
            extra_tools,
            Duration::from_secs(30),
        )
    }

    fn build(
        deps_provider: Arc<dyn LlmProvider>,
        provider: Arc<FakeProvider>,
        extra_tools: Vec<Arc<dyn Tool>>,
        confirm_timeout: Duration,
    ) -> Self {
        let db = open_memory().unwrap();
        let emitter = Arc::new(CollectingEmitter::default());
        let em: Arc<dyn Emitter> = emitter.clone();
        let (tx, rx) = mpsc::unbounded_channel();
        let em2 = em.clone();
        let broker = ConfirmationBroker::new(
            Box::new(move |r| {
                em2.emit(AgentEvent::ConfirmRequest { request: r.clone() });
                let _ = tx.send(r);
            }),
            confirm_timeout,
            None,
        );
        let mut registry = ToolRegistry::with_agent_tools();
        for t in extra_tools {
            registry.register(t).unwrap();
        }
        let settings = SettingsRepo::new(db.clone());
        let audit = AuditRepo::new(db.clone());
        let memories = MemoryRepo::new(db.clone());
        let conversations = ConversationsRepo::new(db);
        let runner = AgentRunner::new(RunnerDeps {
            provider: deps_provider,
            registry: Arc::new(registry),
            broker: broker.clone(),
            emitter: em,
            settings: settings.clone(),
            audit: audit.clone(),
            conversations: conversations.clone(),
        });
        runner.set_memories(memories.clone());
        Self {
            runner,
            emitter,
            audit,
            settings,
            conversations,
            memories,
            broker,
            provider,
            confirm_rx: Mutex::new(Some(rx)),
        }
    }

    /// Answers every confirmation request with `approve`.
    pub fn auto_respond(&self, approve: bool) {
        let mut rx = self
            .confirm_rx
            .lock()
            .unwrap()
            .take()
            .expect("auto_respond called twice");
        let broker = self.broker.clone();
        tokio::spawn(async move {
            while let Some(r) = rx.recv().await {
                broker.respond(&r.id, approve);
            }
        });
    }

    /// Starts a task and waits for `task-finished`.
    pub async fn run(&self, text: &str) -> (TaskStatus, String) {
        self.runner.start(None, text).unwrap();
        self.wait_finished().await
    }

    pub async fn wait_finished(&self) -> (TaskStatus, String) {
        for _ in 0..600 {
            if let Some(AgentEvent::TaskFinished {
                status, message, ..
            }) = self
                .emitter
                .events()
                .into_iter()
                .find(|e| matches!(e, AgentEvent::TaskFinished { .. }))
            {
                return (status, message);
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!(
            "task did not finish in time; events: {:?}",
            self.emitter.events()
        );
    }

    pub fn tool_audit(&self) -> Vec<crate::types::AuditEntry> {
        let mut v: Vec<_> = self
            .audit
            .list(500, 0)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind == "tool")
            .collect();
        v.reverse();
        v
    }
}
