//! Internal agent tools (Phase 1). They do not touch the PC: they expose the
//! plan/progress (S3) and let the agent ask when the instruction is ambiguous.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{Control, Prepared, Tool, ToolCtx, ToolResult};
use crate::policy::ToolCategory;
use crate::types::{PlanStep, PlanStepStatus, RiskLevel};

pub fn all() -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(AskUser { name: "ask_user" }),
        Arc::new(PlanSet),
        Arc::new(PlanUpdate),
    ]
}

/// Test helper: an agent tool under an arbitrary name.
#[cfg(test)]
pub fn named_for_test(name: &'static str) -> Arc<dyn Tool> {
    Arc::new(AskUser { name })
}

fn parse<T: for<'de> Deserialize<'de>>(input: &Value, what: &str) -> Result<T, String> {
    serde_json::from_value(input.clone())
        .map_err(|_| format!("Parámetros no válidos para «{what}»: revisa los campos y sus tipos."))
}

// ------------------------------------------------------------------ plan_set

#[derive(Default)]
struct PlanSet;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlanSetInput {
    steps: Vec<String>,
}

impl Tool for PlanSet {
    fn name(&self) -> &str {
        "plan_set"
    }
    fn description(&self) -> &str {
        "Define el plan de una tarea de varios pasos antes de ejecutarla. Úsalo siempre que la tarea tenga 2 o más pasos. Los pasos se muestran al usuario."
    }
    fn level(&self) -> RiskLevel {
        RiskLevel::Read
    }
    fn category(&self) -> ToolCategory {
        ToolCategory::Agent
    }
    fn untrusted_output(&self) -> bool {
        false
    }
    fn json_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "steps": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": 30,
                    "items": {"type": "string", "minLength": 1, "maxLength": 200}
                }
            },
            "required": ["steps"],
            "additionalProperties": false
        })
    }
    fn prepare(&self, input: &Value) -> Result<Prepared, String> {
        let parsed: PlanSetInput = parse(input, self.name())?;
        let steps: Vec<String> = parsed.steps.iter().map(|s| s.trim().to_string()).collect();
        if steps.is_empty() || steps.len() > 30 {
            return Err("El plan debe tener entre 1 y 30 pasos.".into());
        }
        if steps
            .iter()
            .any(|s| s.is_empty() || s.chars().count() > 200)
        {
            return Err("Cada paso debe tener entre 1 y 200 caracteres.".into());
        }
        Ok(Prepared {
            action: "Mostrar plan".into(),
            target: format!("{} pasos", steps.len()),
            targets: vec![],
            action_text: None,
            input: json!({ "steps": steps }),
        })
    }
    fn execute<'a>(
        &'a self,
        prepared: &'a Prepared,
        ctx: &'a ToolCtx,
    ) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let Ok(input) = serde_json::from_value::<PlanSetInput>(prepared.input.clone()) else {
                return ToolResult::err("Parámetros no válidos.");
            };
            ctx.plan.set(
                input
                    .steps
                    .into_iter()
                    .map(|title| PlanStep {
                        title,
                        status: PlanStepStatus::Pending,
                        note: None,
                    })
                    .collect(),
            );
            ToolResult::ok("Plan mostrado al usuario.")
        })
    }
}

// --------------------------------------------------------------- plan_update

#[derive(Default)]
struct PlanUpdate;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PlanUpdateInput {
    index: u64,
    status: UpdateStatus,
    note: Option<String>,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum UpdateStatus {
    InProgress,
    Done,
    Failed,
}

impl Tool for PlanUpdate {
    fn name(&self) -> &str {
        "plan_update"
    }
    fn description(&self) -> &str {
        "Actualiza el estado de un paso del plan (índice desde 0). Marca in_progress al empezarlo y done solo después de verificar el resultado real."
    }
    fn level(&self) -> RiskLevel {
        RiskLevel::Read
    }
    fn category(&self) -> ToolCategory {
        ToolCategory::Agent
    }
    fn untrusted_output(&self) -> bool {
        false
    }
    fn json_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "index": {"type": "integer", "minimum": 0},
                "status": {"type": "string", "enum": ["in_progress", "done", "failed"]},
                "note": {"type": "string", "maxLength": 300}
            },
            "required": ["index", "status"],
            "additionalProperties": false
        })
    }
    fn prepare(&self, input: &Value) -> Result<Prepared, String> {
        let parsed: PlanUpdateInput = parse(input, self.name())?;
        if parsed
            .note
            .as_ref()
            .is_some_and(|n| n.chars().count() > 300)
        {
            return Err("La nota no puede superar los 300 caracteres.".into());
        }
        let mut normalized = json!({ "index": parsed.index, "status": match parsed.status {
            UpdateStatus::InProgress => "in_progress",
            UpdateStatus::Done => "done",
            UpdateStatus::Failed => "failed",
        }});
        if let Some(n) = parsed.note.filter(|n| !n.is_empty()) {
            normalized["note"] = json!(n);
        }
        Ok(Prepared {
            action: "Actualizar progreso".into(),
            target: format!("paso {}", parsed.index + 1),
            targets: vec![],
            action_text: None,
            input: normalized,
        })
    }
    fn execute<'a>(
        &'a self,
        prepared: &'a Prepared,
        ctx: &'a ToolCtx,
    ) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let Ok(input) = serde_json::from_value::<PlanUpdateInput>(prepared.input.clone())
            else {
                return ToolResult::err("Parámetros no válidos.");
            };
            let mut plan = ctx.plan.get();
            let len = plan.len();
            let Some(step) = plan.get_mut(input.index as usize) else {
                return ToolResult::err(format!(
                    "No existe el paso {}. El plan tiene {len} pasos.",
                    input.index
                ));
            };
            step.status = match input.status {
                UpdateStatus::InProgress => PlanStepStatus::InProgress,
                UpdateStatus::Done => PlanStepStatus::Done,
                UpdateStatus::Failed => PlanStepStatus::Failed,
            };
            if let Some(n) = input.note {
                step.note = Some(n);
            }
            ctx.plan.set(plan);
            ToolResult::ok("Progreso actualizado.")
        })
    }
}

// ------------------------------------------------------------------ ask_user

struct AskUser {
    name: &'static str,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AskUserInput {
    question: String,
}

impl Tool for AskUser {
    fn name(&self) -> &str {
        self.name
    }
    fn description(&self) -> &str {
        "Haz una pregunta al usuario cuando la instrucción sea ambigua o falte un dato. La tarea se pausa hasta que responda."
    }
    fn level(&self) -> RiskLevel {
        RiskLevel::Read
    }
    fn category(&self) -> ToolCategory {
        ToolCategory::Agent
    }
    fn untrusted_output(&self) -> bool {
        false
    }
    fn json_schema(&self) -> Value {
        json!({
            "type": "object",
            "properties": {"question": {"type": "string", "minLength": 1, "maxLength": 1000}},
            "required": ["question"],
            "additionalProperties": false
        })
    }
    fn prepare(&self, input: &Value) -> Result<Prepared, String> {
        let parsed: AskUserInput = parse(input, "ask_user")?;
        let q = parsed.question.trim().to_string();
        if q.is_empty() || q.chars().count() > 1000 {
            return Err("La pregunta debe tener entre 1 y 1000 caracteres.".into());
        }
        Ok(Prepared {
            action: "Preguntar al usuario".into(),
            target: "chat".into(),
            targets: vec![],
            action_text: None,
            input: json!({ "question": q }),
        })
    }
    fn execute<'a>(
        &'a self,
        prepared: &'a Prepared,
        _ctx: &'a ToolCtx,
    ) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let q = prepared
                .input
                .get("question")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            ToolResult {
                ok: true,
                content: q,
                control: Some(Control::AskUser),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emitter::{CollectingEmitter, Emitter};
    use crate::storage::settings::default_settings;
    use crate::tools::PlanHandle;
    use crate::types::AgentEvent;
    use tokio_util::sync::CancellationToken;

    fn ctx() -> (ToolCtx, Arc<CollectingEmitter>) {
        let em = Arc::new(CollectingEmitter::default());
        let emitter: Arc<dyn Emitter> = em.clone();
        (
            ToolCtx {
                task_id: "t".into(),
                cancel: CancellationToken::new(),
                settings: default_settings(),
                plan: Arc::new(PlanHandle::new("t", emitter.clone())),
                emitter,
            },
            em,
        )
    }

    fn tool(name: &str) -> Arc<dyn Tool> {
        all().into_iter().find(|t| t.name() == name).unwrap()
    }

    #[test]
    fn plan_set_validates_and_trims() {
        let t = tool("plan_set");
        let p = t.prepare(&json!({"steps": ["  uno ", "dos"]})).unwrap();
        assert_eq!(p.input, json!({"steps": ["uno", "dos"]}));
        assert_eq!(p.target, "2 pasos");
        assert!(p.targets.is_empty());
        assert!(t.prepare(&json!({"steps": []})).is_err());
        assert!(t.prepare(&json!({"steps": ["  "]})).is_err());
        assert!(t.prepare(&json!({"steps": ["x".repeat(201)]})).is_err());
        assert!(t.prepare(&json!({"steps": vec!["x"; 31]})).is_err());
        assert!(t.prepare(&json!({"steps": ["a"], "extra": 1})).is_err());
        assert!(t.prepare(&json!({})).is_err());
    }

    #[tokio::test]
    async fn plan_set_and_update_drive_the_visible_plan() {
        let (c, em) = ctx();
        let set = tool("plan_set");
        let r = set
            .execute(&set.prepare(&json!({"steps": ["a", "b"]})).unwrap(), &c)
            .await;
        assert!(r.ok);
        let upd = tool("plan_update");
        let r = upd
            .execute(
                &upd.prepare(&json!({"index": 1, "status": "done", "note": "ok"}))
                    .unwrap(),
                &c,
            )
            .await;
        assert!(r.ok);
        let plan = c.plan.get();
        assert_eq!(plan[0].status, PlanStepStatus::Pending);
        assert_eq!(plan[1].status, PlanStepStatus::Done);
        assert_eq!(plan[1].note.as_deref(), Some("ok"));
        let plans = em
            .events()
            .into_iter()
            .filter(|e| matches!(e, AgentEvent::Plan { .. }))
            .count();
        assert_eq!(plans, 2);
    }

    #[tokio::test]
    async fn plan_update_rejects_unknown_index_without_changing_the_plan() {
        let (c, _) = ctx();
        let set = tool("plan_set");
        set.execute(&set.prepare(&json!({"steps": ["a"]})).unwrap(), &c)
            .await;
        let upd = tool("plan_update");
        let r = upd
            .execute(
                &upd.prepare(&json!({"index": 5, "status": "done"})).unwrap(),
                &c,
            )
            .await;
        assert!(!r.ok);
        assert!(r.content.contains("No existe el paso 5"));
        assert_eq!(c.plan.get()[0].status, PlanStepStatus::Pending);
    }

    #[test]
    fn plan_update_validates_input() {
        let t = tool("plan_update");
        assert!(t.prepare(&json!({"index": -1, "status": "done"})).is_err());
        assert!(t
            .prepare(&json!({"index": 0, "status": "pending"}))
            .is_err());
        assert!(t
            .prepare(&json!({"index": 0, "status": "done", "note": "x".repeat(301)}))
            .is_err());
        assert_eq!(
            t.prepare(&json!({"index": 0, "status": "done"}))
                .unwrap()
                .target,
            "paso 1"
        );
    }

    #[tokio::test]
    async fn ask_user_returns_the_question_with_a_control_signal() {
        let (c, _) = ctx();
        let t = tool("ask_user");
        assert!(t.prepare(&json!({"question": "   "})).is_err());
        let r = t
            .execute(
                &t.prepare(&json!({"question": " ¿Cuál carpeta? "})).unwrap(),
                &c,
            )
            .await;
        assert_eq!(
            r,
            ToolResult {
                ok: true,
                content: "¿Cuál carpeta?".into(),
                control: Some(Control::AskUser)
            }
        );
    }
}
