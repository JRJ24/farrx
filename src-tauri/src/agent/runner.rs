//! AgentRunner (S3, S8, S11, S12): runs one task at a time through the tool-calling loop.

use std::sync::{Arc, Mutex, OnceLock};

use tokio_util::sync::CancellationToken;

use super::prompt::system_prompt_with_memories;
use super::redact::redact;
use super::untrusted::wrap_untrusted;
use crate::confirm::{ConfirmationBroker, NewConfirmation};
use crate::emitter::Emitter;
use crate::llm::pricing::cost_with;
use crate::llm::{
    LlmContentBlock, LlmError, LlmMessage, LlmProvider, LlmRequest, LlmResponse, LlmRole,
    LlmStopReason,
};
use crate::policy::{evaluate_policy, Decision, PolicyRequest};
use crate::storage::{now_iso, AuditInput, AuditRepo, ConversationsRepo, MemoryRepo, SettingsRepo};
use crate::tools::screen::{self, ScreenImage};
use crate::tools::{Control, PlanHandle, ToolCtx, ToolRegistry, ToolResult};
use crate::types::{AgentEvent, AuditDecision, NewEgress, Settings, TaskStatus, ToolEventStatus};

const MAX_TOKENS: u32 = 4096;
const HISTORY_MESSAGES: usize = 60;
const MAX_CONSECUTIVE_FAILURES: u32 = 3;

pub struct RunnerDeps {
    pub provider: Arc<dyn LlmProvider>,
    pub registry: Arc<ToolRegistry>,
    pub broker: Arc<ConfirmationBroker>,
    pub emitter: Arc<dyn Emitter>,
    pub settings: SettingsRepo,
    pub audit: AuditRepo,
    pub conversations: ConversationsRepo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartedTask {
    pub task_id: String,
    pub conversation_id: String,
}

struct Active {
    task_id: String,
    cancel: CancellationToken,
}

pub struct AgentRunner {
    deps: RunnerDeps,
    active: Mutex<Option<Active>>,
    /// The user's memories for the system prompt (S24). Set once at startup.
    memories: OnceLock<MemoryRepo>,
}

/// The result of a task started with [`AgentRunner::start_observed`].
pub type TaskOutcome = (TaskStatus, String);

/// How a single tool call ended (drives the consecutive-failure counter).
#[derive(Debug, PartialEq, Eq)]
enum RunKind {
    Executed { ok: bool },
    Invalid,
    Denied,
    Rejected,
}

struct ToolRun {
    content: String,
    /// Redacted content before the untrusted wrapper (what the user may be shown).
    plain: String,
    is_error: bool,
    kind: RunKind,
    control: Option<Control>,
    /// Screenshots the tool produced (S26): they travel inside the tool_result, never in text.
    images: Vec<ScreenImage>,
}

impl ToolRun {
    fn failure(kind: RunKind, content: String) -> Self {
        Self {
            plain: content.clone(),
            content,
            is_error: true,
            kind,
            control: None,
            images: Vec::new(),
        }
    }
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() > max {
        format!("{}…", s.chars().take(max).collect::<String>())
    } else {
        s.to_string()
    }
}

impl AgentRunner {
    pub fn new(deps: RunnerDeps) -> Arc<Self> {
        Arc::new(Self {
            deps,
            active: Mutex::new(None),
            memories: OnceLock::new(),
        })
    }

    /// Makes the user's memories part of every task's system prompt. Only the first call counts.
    pub fn set_memories(&self, repo: MemoryRepo) {
        let _ = self.memories.set(repo);
    }

    fn active(&self) -> std::sync::MutexGuard<'_, Option<Active>> {
        self.active.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn is_running(&self) -> bool {
        self.active().is_some()
    }

    /// Kill switch (S12): cancels the running task and rejects pending confirmations.
    pub fn stop(&self) {
        if let Some(a) = self.active().as_ref() {
            a.cancel.cancel();
        }
        self.deps.broker.reject_all();
    }

    /// Validates, stores the user message and starts the task in the background.
    pub fn start(
        self: &Arc<Self>,
        conversation_id: Option<String>,
        text: &str,
    ) -> Result<StartedTask, String> {
        self.start_inner(conversation_id, text, None)
    }

    /// Like [`start`](Self::start), and also reports how the task ended (used by routines,
    /// which run through exactly the same loop, policy and confirmations as a chat task).
    /// The runner is free again when the outcome arrives.
    pub fn start_observed(
        self: &Arc<Self>,
        conversation_id: Option<String>,
        text: &str,
    ) -> Result<(StartedTask, tokio::sync::oneshot::Receiver<TaskOutcome>), String> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let started = self.start_inner(conversation_id, text, Some(tx))?;
        Ok((started, rx))
    }

    fn start_inner(
        self: &Arc<Self>,
        conversation_id: Option<String>,
        text: &str,
        done: Option<tokio::sync::oneshot::Sender<TaskOutcome>>,
    ) -> Result<StartedTask, String> {
        let text = text.trim();
        let mut slot = self.active();
        if slot.is_some() {
            return Err("Ya hay una tarea en curso. Espera a que termine o pulsa Detener.".into());
        }
        let db_err = |e: crate::storage::StorageError| e.to_string();
        let conversation_id = match conversation_id {
            Some(id) => {
                if !self.deps.conversations.exists(&id).map_err(db_err)? {
                    return Err("La conversación no existe.".into());
                }
                id
            }
            None => self
                .deps
                .conversations
                .create(&clip(text, 60))
                .map_err(db_err)?,
        };
        self.deps
            .conversations
            .append(&conversation_id, &LlmMessage::user_text(text), text)
            .map_err(db_err)?;
        let task_id = uuid::Uuid::new_v4().to_string();
        let cancel = CancellationToken::new();
        *slot = Some(Active {
            task_id: task_id.clone(),
            cancel: cancel.clone(),
        });
        drop(slot);

        let this = self.clone();
        let (tid, cid, first_text) = (task_id.clone(), conversation_id.clone(), text.to_string());
        tokio::spawn(async move {
            this.deps.emitter.emit(AgentEvent::TaskStarted {
                task_id: tid.clone(),
                conversation_id: cid.clone(),
            });
            this.audit_task(
                &tid,
                "Tarea iniciada",
                None,
                Some(redact(&clip(&first_text, 200))),
            );
            // The inner task isolates panics so the slot is always released.
            let inner = {
                let (this, tid, cid, cancel) =
                    (this.clone(), tid.clone(), cid.clone(), cancel.clone());
                tokio::spawn(async move { this.run_task(&tid, &cid, &cancel).await })
            };
            let (status, message) = match inner.await {
                Ok(r) => r,
                Err(_) => (
                    TaskStatus::Failed,
                    "Error interno inesperado: la tarea se detuvo.".to_string(),
                ),
            };
            {
                let mut slot = this.active();
                if slot.as_ref().is_some_and(|a| a.task_id == tid) {
                    *slot = None;
                }
            }
            this.audit_task(
                &tid,
                "Tarea finalizada",
                Some(format!("{status:?}")),
                Some(redact(&clip(&message, 300))),
            );
            this.deps.emitter.emit(AgentEvent::TaskFinished {
                task_id: tid,
                status,
                message: message.clone(),
            });
            if let Some(done) = done {
                let _ = done.send((status, message));
            }
        });
        Ok(StartedTask {
            task_id,
            conversation_id,
        })
    }

    fn audit_task(
        &self,
        task_id: &str,
        action: &str,
        outcome: Option<String>,
        detail: Option<String>,
    ) {
        let _ = self.deps.audit.append(AuditInput {
            task_id: Some(task_id.to_string()),
            kind: "task".into(),
            action: action.into(),
            outcome,
            detail,
            ..Default::default()
        });
    }

    fn event(&self, e: AgentEvent) {
        self.deps.emitter.emit(e);
    }

    /// Runs the loop to completion. Public so tests can drive it without `start`.
    pub async fn run_task(
        &self,
        task_id: &str,
        conversation_id: &str,
        cancel: &CancellationToken,
    ) -> (TaskStatus, String) {
        let d = &self.deps;
        let settings = d.settings.get();
        let plan = Arc::new(PlanHandle::new(task_id, d.emitter.clone()));
        let mut messages = match d.conversations.history(conversation_id, HISTORY_MESSAGES) {
            Ok(m) => m,
            Err(e) => return (TaskStatus::Failed, e.to_string()),
        };
        // Memories are read per task so edits in the Memoria screen apply to the next task.
        let memories = self
            .memories
            .get()
            .and_then(|m| m.list().ok())
            .unwrap_or_default();
        let system = system_prompt_with_memories(&memories);
        // Connector tools can change between tasks (S20): every task gets its own snapshot.
        // Connecting may take a while, so Stop must work here too.
        let registry = tokio::select! {
            r = d.registry.snapshot(cancel) => r,
            _ = cancel.cancelled() => return stopped(),
        };
        let tools = registry.specs();
        let mut steps: i64 = 0;
        let mut cost = 0.0_f64;
        let mut tainted = false;
        let mut failures: u32 = 0;
        // Descriptions of the screenshots currently in the context (only the latest is kept).
        let mut shots: Vec<String> = Vec::new();

        loop {
            if cancel.is_cancelled() {
                return stopped();
            }
            if steps >= settings.max_steps {
                return (
                    TaskStatus::LimitReached,
                    format!("Se alcanzó el límite de {} pasos por tarea. Puedes subirlo en Configuración.", settings.max_steps),
                );
            }
            if cost >= settings.max_cost_usd {
                return (
                    TaskStatus::LimitReached,
                    format!(
                        "Se alcanzó el límite de gasto por tarea (US$ {:.2} de US$ {:.2}). Puedes subirlo en Configuración.",
                        cost, settings.max_cost_usd
                    ),
                );
            }

            let request = LlmRequest {
                model: settings.model.clone(),
                system: system.clone(),
                messages: messages.clone(),
                tools: tools.clone(),
                max_tokens: MAX_TOKENS,
            };
            // S11: record and announce what leaves the machine, before sending it.
            if let Err(e) = self.record_egress(task_id, &request, &shots) {
                return (TaskStatus::Failed, format!("No se envió nada a la IA porque no se pudo registrar la salida de datos: {e}"));
            }
            steps += 1;

            let on_text = |delta: &str| {
                d.emitter.emit(AgentEvent::TextDelta {
                    task_id: task_id.to_string(),
                    delta: delta.to_string(),
                });
            };
            let result: Result<LlmResponse, LlmError> = tokio::select! {
                r = d.provider.stream(&request, &on_text, cancel) => r,
                _ = cancel.cancelled() => return stopped(),
            };
            let response = match result {
                Ok(r) => r,
                Err(e) if e.cancelled || cancel.is_cancelled() => return stopped(),
                Err(e) => return (TaskStatus::Failed, e.message),
            };
            // The user's own price for this model wins; otherwise the provider decides
            // (live price, built-in table, free if local, or the conservative default).
            let user_price = settings.model_prices.get(&settings.model).copied();
            let (price, _) = d.provider.price(&settings.model, user_price);
            cost += cost_with(price, &response.usage);
            if response.usage.estimated {
                self.audit_task(
                    task_id,
                    "Uso estimado",
                    None,
                    Some(
                        "El proveedor no informó los tokens usados; el coste se estima por exceso."
                            .into(),
                    ),
                );
            }
            self.event(AgentEvent::Usage {
                task_id: task_id.to_string(),
                steps,
                cost_usd: cost,
            });

            let text: String = response
                .content
                .iter()
                .filter_map(|b| {
                    if let LlmContentBlock::Text { text } = b {
                        Some(text.as_str())
                    } else {
                        None
                    }
                })
                .collect();
            let assistant = LlmMessage {
                role: LlmRole::Assistant,
                content: response.content.clone(),
            };
            if !assistant.content.is_empty() {
                if let Err(e) = d.conversations.append(conversation_id, &assistant, &text) {
                    return (TaskStatus::Failed, e.to_string());
                }
            }

            let uses: Vec<(String, String, serde_json::Value)> = response
                .content
                .iter()
                .filter_map(|b| match b {
                    LlmContentBlock::ToolUse { id, name, input } => {
                        Some((id.clone(), name.clone(), input.clone()))
                    }
                    _ => None,
                })
                .collect();

            if uses.is_empty() {
                if cancel.is_cancelled() {
                    return stopped();
                }
                return match response.stop_reason {
                    LlmStopReason::Refusal => (
                        TaskStatus::Failed,
                        "La IA rechazó responder a esta solicitud.".to_string(),
                    ),
                    LlmStopReason::MaxTokens => (
                        TaskStatus::Completed,
                        "La respuesta se cortó por alcanzar el máximo de longitud.".to_string(),
                    ),
                    _ => (TaskStatus::Completed, "Tarea completada.".to_string()),
                };
            }

            // Every tool_use must get a tool_result, even when the task stops half way,
            // or the stored history would be rejected by the API next time.
            let mut results: Vec<LlmContentBlock> = Vec::with_capacity(uses.len());
            let mut halt: Option<(TaskStatus, String)> = None;
            let mut question: Option<String> = None;
            let mut last_error = String::new();
            let mut new_images: Vec<ScreenImage> = Vec::new();
            for (id, name, input) in uses {
                if cancel.is_cancelled() {
                    results.push(skipped(
                        &id,
                        "La tarea fue detenida por el usuario; esta acción no se ejecutó.",
                    ));
                    continue;
                }
                if halt.is_some() {
                    results.push(skipped(
                        &id,
                        "Esta acción no se ejecutó porque la tarea se detuvo.",
                    ));
                    continue;
                }
                let run = self
                    .run_tool(
                        &registry,
                        task_id,
                        &settings,
                        &plan,
                        cancel,
                        &name,
                        &input,
                        &mut tainted,
                    )
                    .await;
                match run.kind {
                    RunKind::Executed { ok: true } => failures = 0,
                    RunKind::Executed { ok: false } | RunKind::Invalid => {
                        failures += 1;
                        last_error = clip(&run.content, 300);
                    }
                    RunKind::Denied | RunKind::Rejected => {}
                }
                if run.control == Some(Control::AskUser) && !run.is_error {
                    // The model-facing result stays wrapped (and the task tainted), but the question
                    // shown to the user is the unwrapped text: AskUser texts from web tools are fixed
                    // Farrx messages (challenge pause) or the model's own request, never page text.
                    question = Some(run.plain.clone());
                    results.push(LlmContentBlock::ToolResult {
                        tool_use_id: id,
                        content: "Pregunta enviada al usuario; espera su respuesta.".into(),
                        is_error: false,
                    });
                    halt = Some((
                        TaskStatus::WaitingUser,
                        "Esperando tu respuesta.".to_string(),
                    ));
                    continue;
                }
                results.push(LlmContentBlock::ToolResult {
                    tool_use_id: id,
                    content: run.content,
                    is_error: run.is_error,
                });
                for img in run.images {
                    results.push(LlmContentBlock::Image {
                        media_type: img.media_type.clone(),
                        data_base64: img.data_base64.clone(),
                    });
                    new_images.push(img);
                }
                if failures >= MAX_CONSECUTIVE_FAILURES {
                    halt = Some((
                        TaskStatus::Failed,
                        format!(
                            "Me detuve tras {MAX_CONSECUTIVE_FAILURES} intentos fallidos seguidos. Último problema: {last_error} Revisa la causa o dame más información para continuar."
                        ),
                    ));
                }
            }
            let result_msg = LlmMessage {
                role: LlmRole::User,
                content: results,
            };
            // Screenshots live only in this task's context: the stored history keeps the text.
            let stored = LlmMessage {
                role: LlmRole::User,
                content: result_msg
                    .content
                    .iter()
                    .filter(|b| !matches!(b, LlmContentBlock::Image { .. }))
                    .cloned()
                    .collect(),
            };
            if let Err(e) = d.conversations.append(conversation_id, &stored, "") {
                return (TaskStatus::Failed, e.to_string());
            }
            if let Some(q) = &question {
                let q_msg = LlmMessage {
                    role: LlmRole::Assistant,
                    content: vec![LlmContentBlock::Text { text: q.clone() }],
                };
                if let Err(e) = d.conversations.append(conversation_id, &q_msg, q) {
                    return (TaskStatus::Failed, e.to_string());
                }
                let prefix = if text.is_empty() { "" } else { "\n\n" };
                self.event(AgentEvent::TextDelta {
                    task_id: task_id.to_string(),
                    delta: format!("{prefix}{q}"),
                });
            }
            if cancel.is_cancelled() {
                return stopped();
            }
            if let Some(h) = halt {
                return h;
            }
            if !new_images.is_empty() {
                for m in messages.iter_mut() {
                    m.content
                        .retain(|b| !matches!(b, LlmContentBlock::Image { .. }));
                }
                shots = new_images.into_iter().map(|i| i.caption).collect();
            }
            messages.push(assistant);
            messages.push(result_msg);
        }
    }

    fn record_egress(
        &self,
        task_id: &str,
        request: &LlmRequest,
        shots: &[String],
    ) -> Result<(), String> {
        let mut text_bytes = request.system.len();
        let mut images = 0usize;
        for m in &request.messages {
            for b in &m.content {
                match b {
                    LlmContentBlock::Text { text } => text_bytes += text.len(),
                    LlmContentBlock::ToolUse { name, input, .. } => {
                        text_bytes += name.len() + input.to_string().len()
                    }
                    LlmContentBlock::ToolResult { content, .. } => text_bytes += content.len(),
                    LlmContentBlock::Image { .. } => images += 1,
                }
            }
        }
        let provider = self.deps.provider.id().to_string();
        let label = self.deps.provider.label();
        let destination = if self.deps.provider.is_local() {
            format!("Se procesa en este PC con {label} ({})", request.model)
        } else {
            format!("Se envía a {label} ({})", request.model)
        };
        let entry = NewEgress {
            ts: now_iso(),
            task_id: Some(task_id.to_string()),
            provider: provider.clone(),
            model: request.model.clone(),
            text_bytes: text_bytes as i64,
            image_count: images as i64,
            summary: {
                let base = format!(
                    "{destination}: instrucciones del sistema, {} mensajes del historial, {} herramientas disponibles, {text_bytes} bytes de texto y {images} imágenes.",
                    request.messages.len(),
                    request.tools.len()
                );
                if images > 0 && !shots.is_empty() {
                    format!("{base} Incluye: {}.", shots.join(" · "))
                } else {
                    base
                }
            },
        };
        self.deps
            .audit
            .append_egress(&entry)
            .map_err(|e| e.to_string())?;
        self.event(AgentEvent::Egress {
            task_id: task_id.to_string(),
            entry,
        });
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_tool(
        &self,
        registry: &ToolRegistry,
        task_id: &str,
        settings: &Settings,
        plan: &Arc<PlanHandle>,
        cancel: &CancellationToken,
        name: &str,
        input: &serde_json::Value,
        tainted: &mut bool,
    ) -> ToolRun {
        let d = &self.deps;
        let tool_event =
            |action: &str, target: &str, status: ToolEventStatus, message: Option<String>| {
                d.emitter.emit(AgentEvent::Tool {
                    task_id: task_id.to_string(),
                    tool: name.to_string(),
                    action: action.to_string(),
                    target: target.to_string(),
                    status,
                    message,
                });
            };
        let audit = |action: &str,
                     target: Option<&str>,
                     decision: AuditDecision,
                     outcome: &str,
                     detail: Option<String>| {
            let _ = d.audit.append(AuditInput {
                task_id: Some(task_id.to_string()),
                kind: "tool".into(),
                tool: Some(name.to_string()),
                action: action.to_string(),
                target: target.map(str::to_string),
                decision: Some(decision),
                outcome: Some(outcome.to_string()),
                detail,
            });
        };

        let Some(tool) = registry.get(name) else {
            let msg = format!("La herramienta «{}» no existe.", clip(name, 64));
            audit(
                "Herramienta desconocida",
                None,
                AuditDecision::Denied,
                "error",
                Some(msg.clone()),
            );
            tool_event(
                "Herramienta desconocida",
                name,
                ToolEventStatus::Denied,
                Some(msg.clone()),
            );
            return ToolRun::failure(RunKind::Invalid, msg);
        };

        // A model that cannot read images must not get screenshots: refuse before capturing.
        if name == "screen_capture" && d.provider.supports_images(&settings.model) == Some(false) {
            let msg = format!(
                "El modelo «{}» no admite imágenes, así que no puedo capturar la pantalla. Cambia a un modelo con visión (por ejemplo Claude, GPT-4o o Gemini) en Configuración, o usa otra forma de hacerlo.",
                clip(&settings.model, 64)
            );
            audit(
                "Captura de pantalla rechazada",
                None,
                AuditDecision::Denied,
                "denied",
                Some(msg.clone()),
            );
            tool_event(
                "Captura de pantalla",
                "",
                ToolEventStatus::Denied,
                Some(msg.clone()),
            );
            return ToolRun::failure(RunKind::Denied, msg);
        }

        let prepared = match tool.prepare(input) {
            Ok(p) => p,
            Err(e) => {
                audit(
                    name,
                    None,
                    AuditDecision::NotApplicable,
                    "error",
                    Some(redact(&clip(&e, 500))),
                );
                tool_event(name, "", ToolEventStatus::Error, Some(clip(&e, 300)));
                return ToolRun::failure(RunKind::Invalid, e);
            }
        };

        let decision = evaluate_policy(&PolicyRequest {
            tool: name,
            level: tool.level(),
            category: tool.category(),
            targets: &prepared.targets,
            tainted: *tainted,
            settings,
            action_text: prepared
                .action_text
                .as_deref()
                .or(Some(prepared.action.as_str())),
        });

        let audit_decision = match decision {
            Decision::Deny { reason } => {
                audit(
                    &prepared.action,
                    Some(&prepared.target),
                    AuditDecision::Denied,
                    "denied",
                    Some(reason.clone()),
                );
                tool_event(
                    &prepared.action,
                    &prepared.target,
                    ToolEventStatus::Denied,
                    Some(reason.clone()),
                );
                return ToolRun::failure(RunKind::Denied, format!("Acción denegada: {reason}"));
            }
            Decision::Confirm { reason } => {
                let approved = d
                    .broker
                    .request(
                        NewConfirmation {
                            task_id: task_id.to_string(),
                            tool: name.to_string(),
                            action: prepared.action.clone(),
                            target: prepared.target.clone(),
                            level: tool.level(),
                            reason,
                            details: serde_json::to_string_pretty(&prepared.input)
                                .unwrap_or_default(),
                        },
                        cancel,
                    )
                    .await;
                if !approved {
                    audit(
                        &prepared.action,
                        Some(&prepared.target),
                        AuditDecision::Rejected,
                        "rejected",
                        None,
                    );
                    tool_event(
                        &prepared.action,
                        &prepared.target,
                        ToolEventStatus::Rejected,
                        None,
                    );
                    return ToolRun::failure(
                        RunKind::Rejected,
                        "El usuario rechazó esta acción (o no respondió a tiempo). No se ejecutó; no la repitas.".into(),
                    );
                }
                AuditDecision::Confirmed
            }
            Decision::Allow => AuditDecision::Allowed,
        };

        tool_event(
            &prepared.action,
            &prepared.target,
            ToolEventStatus::Running,
            None,
        );
        let ctx = ToolCtx {
            task_id: task_id.to_string(),
            cancel: cancel.clone(),
            settings: settings.clone(),
            plan: plan.clone(),
            emitter: d.emitter.clone(),
        };
        // S13: nothing runs unlogged. Record the start before executing.
        if let Err(e) = d.audit.append(AuditInput {
            task_id: Some(task_id.to_string()),
            kind: "tool".into(),
            tool: Some(name.to_string()),
            action: prepared.action.clone(),
            target: Some(prepared.target.clone()),
            decision: Some(audit_decision),
            outcome: Some("started".into()),
            detail: None,
        }) {
            let msg = format!(
                "No se pudo registrar la acción en el registro ({e}); por seguridad no se ejecutó."
            );
            tool_event(
                &prepared.action,
                &prepared.target,
                ToolEventStatus::Error,
                Some(msg.clone()),
            );
            return ToolRun::failure(RunKind::Invalid, msg);
        }
        // A screenshot left behind by an interrupted run must never reach this one.
        let _ = screen::take_images(task_id);
        // S12: Stop must not depend on the tool honoring its token.
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => ToolResult {
                ok: false,
                content: "Tarea detenida por el usuario.".into(),
                control: None,
            },
            r = tool.execute(&prepared, &ctx) => r,
        };

        let images = if result.ok {
            screen::take_images(task_id)
        } else {
            let _ = screen::take_images(task_id);
            Vec::new()
        };
        let mut content = redact(&result.content);
        let plain = content.clone();
        if tool.untrusted_output() {
            *tainted = true;
            content = wrap_untrusted(name, &content);
        }
        let outcome = if result.ok { "ok" } else { "error" };
        audit(
            &prepared.action,
            Some(&prepared.target),
            audit_decision,
            outcome,
            Some(clip(&content, 1000)),
        );
        tool_event(
            &prepared.action,
            &prepared.target,
            if result.ok {
                ToolEventStatus::Ok
            } else {
                ToolEventStatus::Error
            },
            if result.ok {
                None
            } else {
                Some(clip(&content, 300))
            },
        );
        ToolRun {
            content,
            plain,
            is_error: !result.ok,
            kind: RunKind::Executed { ok: result.ok },
            control: result.control,
            images,
        }
    }
}

fn stopped() -> (TaskStatus, String) {
    (
        TaskStatus::Stopped,
        "Tarea detenida por el usuario.".to_string(),
    )
}

fn skipped(id: &str, why: &str) -> LlmContentBlock {
    LlmContentBlock::ToolResult {
        tool_use_id: id.to_string(),
        content: why.to_string(),
        is_error: true,
    }
}
