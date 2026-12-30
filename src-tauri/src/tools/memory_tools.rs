//! Memory tools for the agent (S24): `memory_save` and `memory_forget`, both Modify.
//! Confidential data is refused (S9), and because they are Modify the policy always asks
//! when the task has read external content (S8).

use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{Prepared, Tool, ToolCtx, ToolRegistry, ToolResult};
use crate::memory::validate_text;
use crate::policy::ToolCategory;
use crate::storage::MemoryRepo;
use crate::types::{MemorySource, RiskLevel};

pub fn all(repo: MemoryRepo) -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(MemorySave(repo.clone())),
        Arc::new(MemoryForget(repo)),
    ]
}

pub fn register(registry: &mut ToolRegistry, repo: MemoryRepo) -> Result<(), String> {
    for t in all(repo) {
        registry.register(t)?;
    }
    Ok(())
}

fn parse<T: for<'de> Deserialize<'de>>(input: &Value, what: &str) -> Result<T, String> {
    serde_json::from_value(input.clone())
        .map_err(|_| format!("Parámetros no válidos para «{what}»: revisa los campos y sus tipos."))
}

struct MemorySave(MemoryRepo);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveInput {
    text: String,
}

impl Tool for MemorySave {
    fn name(&self) -> &str {
        "memory_save"
    }
    fn description(&self) -> &str {
        "Guarda una preferencia del usuario en su memoria local (máximo 500 caracteres), solo cuando el usuario te pide recordarla o expresa una preferencia duradera. Nunca guardes contraseñas, claves, tokens ni números de tarjeta o cuenta."
    }
    fn level(&self) -> RiskLevel {
        RiskLevel::Modify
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
            "properties": {"text": {"type": "string", "minLength": 1, "maxLength": 500}},
            "required": ["text"],
            "additionalProperties": false
        })
    }
    fn prepare(&self, input: &Value) -> Result<Prepared, String> {
        let parsed: SaveInput = parse(input, self.name())?;
        // Refuses confidential data here, before anyone is asked to confirm it.
        let text = validate_text(&parsed.text)?;
        Ok(Prepared {
            action: format!("Recordar: {text}"),
            target: "Memoria de Farrx".into(),
            targets: vec![],
            action_text: None,
            input: json!({ "text": text }),
        })
    }
    fn execute<'a>(
        &'a self,
        prepared: &'a Prepared,
        _ctx: &'a ToolCtx,
    ) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let Ok(input) = serde_json::from_value::<SaveInput>(prepared.input.clone()) else {
                return ToolResult::err("Parámetros no válidos.");
            };
            match self.0.add(&input.text, MemorySource::Agent) {
                Ok(m) => ToolResult::ok(format!(
                    "Guardado en la memoria (id {}). El usuario puede verlo, editarlo o borrarlo en la pantalla Memoria.",
                    m.id
                )),
                Err(e) => ToolResult::err(e.to_string()),
            }
        })
    }
}

struct MemoryForget(MemoryRepo);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ForgetInput {
    id: i64,
}

#[derive(Deserialize)]
struct ForgetPrepared {
    id: i64,
    text: String,
}

impl Tool for MemoryForget {
    fn name(&self) -> &str {
        "memory_forget"
    }
    fn description(&self) -> &str {
        "Borra una memoria del usuario por su id (el id aparece junto a cada preferencia en las instrucciones). Úsala solo cuando el usuario pida olvidar algo."
    }
    fn level(&self) -> RiskLevel {
        RiskLevel::Modify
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
            "properties": {"id": {"type": "integer", "minimum": 1}},
            "required": ["id"],
            "additionalProperties": false
        })
    }
    fn prepare(&self, input: &Value) -> Result<Prepared, String> {
        let parsed: ForgetInput = parse(input, self.name())?;
        let memory = self
            .0
            .get(parsed.id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("No existe una memoria con el id {}.", parsed.id))?;
        Ok(Prepared {
            action: format!("Olvidar: {}", memory.text),
            target: format!("Memoria de Farrx (id {})", memory.id),
            targets: vec![],
            action_text: None,
            input: json!({ "id": memory.id, "text": memory.text }),
        })
    }
    fn execute<'a>(
        &'a self,
        prepared: &'a Prepared,
        _ctx: &'a ToolCtx,
    ) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let Ok(input) = serde_json::from_value::<ForgetPrepared>(prepared.input.clone()) else {
                return ToolResult::err("Parámetros no válidos.");
            };
            // The user confirmed this exact text: do not delete anything else.
            match self.0.get(input.id) {
                Ok(Some(m)) if m.text == input.text => {}
                Ok(_) => {
                    return ToolResult::err(
                        "La memoria cambió o ya no existe desde la confirmación; no se borró nada.",
                    )
                }
                Err(e) => return ToolResult::err(e.to_string()),
            }
            match self.0.delete(input.id) {
                Ok(_) => ToolResult::ok("Memoria borrada."),
                Err(e) => ToolResult::err(e.to_string()),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::agent::testing::*;
    use crate::memory::SECRET_REFUSAL;
    use crate::storage::open_memory;
    use crate::types::{AgentEvent, ModifyMode, TaskStatus};

    fn repo() -> MemoryRepo {
        MemoryRepo::new(open_memory().unwrap())
    }

    #[test]
    fn both_tools_are_modify_agent_tools() {
        for t in all(repo()) {
            assert_eq!(t.level(), RiskLevel::Modify, "{}", t.name());
            assert_eq!(t.category(), ToolCategory::Agent);
            assert!(!t.untrusted_output());
        }
        let mut names: Vec<_> = all(repo()).iter().map(|t| t.name().to_string()).collect();
        names.sort();
        assert_eq!(names, ["memory_forget", "memory_save"]);
    }

    #[test]
    fn save_action_shows_the_exact_text() {
        let tool = MemorySave(repo());
        let p = tool
            .prepare(&json!({"text": "  Prefiero respuestas breves.  "}))
            .unwrap();
        assert_eq!(p.action, "Recordar: Prefiero respuestas breves.");
        assert!(p.targets.is_empty());
    }

    #[test]
    fn save_refuses_confidential_data_with_a_spanish_message_before_any_confirmation() {
        let tool = MemorySave(repo());
        for text in [
            "mi contraseña es hunter2",
            "mi clave de API: sk-ant-api03-ABCDEFGH12345678",
            "mi tarjeta 4111 1111 1111 1111",
        ] {
            assert_eq!(
                tool.prepare(&json!({"text": text})).unwrap_err(),
                SECRET_REFUSAL
            );
        }
        assert!(tool.prepare(&json!({"text": ""})).is_err());
        assert!(tool.prepare(&json!({"text": "a".repeat(501)})).is_err());
        assert!(tool.prepare(&json!({"text": "ok", "x": 1})).is_err());
        assert!(tool.prepare(&json!({})).is_err());
    }

    #[test]
    fn forget_shows_the_exact_memory_text_and_rejects_unknown_ids() {
        let r = repo();
        let m = r.add("Tutéame siempre", MemorySource::User).unwrap();
        let tool = MemoryForget(r);
        let p = tool.prepare(&json!({"id": m.id})).unwrap();
        assert_eq!(p.action, "Olvidar: Tutéame siempre");
        assert!(tool
            .prepare(&json!({"id": 999}))
            .unwrap_err()
            .contains("No existe"));
        assert!(tool.prepare(&json!({"id": "uno"})).is_err());
        assert!(tool.prepare(&json!({"id": m.id, "x": 1})).is_err());
    }

    async fn run_with(
        r: &MemoryRepo,
        steps: Vec<Step>,
        mode: &str,
        approve: Option<bool>,
    ) -> (Harness, TaskStatus) {
        let h = Harness::new(FakeProvider::new(steps), all(r.clone()));
        h.settings.update(json!({"modifyMode": mode})).unwrap();
        if let Some(a) = approve {
            h.auto_respond(a);
        }
        let (status, _) = h.run("recuerda esto").await;
        (h, status)
    }

    fn confirm_requests(h: &Harness) -> Vec<crate::types::ConfirmationRequest> {
        h.emitter
            .events()
            .into_iter()
            .filter_map(|e| match e {
                AgentEvent::ConfirmRequest { request } => Some(request),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn save_asks_in_confirm_mode_and_stores_on_approval_with_agent_source() {
        let r = repo();
        let (h, status) = run_with(
            &r,
            vec![
                tool_step("memory_save", json!({"text": "Prefiero respuestas breves"})),
                text_step("Guardado"),
            ],
            "confirm",
            Some(true),
        )
        .await;
        assert_eq!(status, TaskStatus::Completed);
        let reqs = confirm_requests(&h);
        assert_eq!(reqs.len(), 1);
        assert_eq!(reqs[0].action, "Recordar: Prefiero respuestas breves");
        let all = r.list().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].source, MemorySource::Agent);
    }

    #[tokio::test]
    async fn a_rejected_save_stores_nothing() {
        let r = repo();
        run_with(
            &r,
            vec![
                tool_step("memory_save", json!({"text": "Prefiero respuestas breves"})),
                text_step("Ok"),
            ],
            "confirm",
            Some(false),
        )
        .await;
        assert!(r.list().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_refused_secret_never_reaches_a_confirmation_or_the_store() {
        let r = repo();
        let (h, _) = run_with(
            &r,
            vec![
                tool_step("memory_save", json!({"text": "mi contraseña es hunter2"})),
                text_step("No puedo"),
            ],
            "auto",
            None,
        )
        .await;
        assert!(confirm_requests(&h).is_empty());
        assert!(r.list().unwrap().is_empty());
        let reqs = h.provider.requests.lock().unwrap();
        let refused = reqs[1].messages.last().unwrap().content.iter().any(|b| {
            matches!(b, crate::llm::LlmContentBlock::ToolResult { content, is_error: true, .. } if content.contains("No guardo contraseñas"))
        });
        assert!(refused);
    }

    #[tokio::test]
    async fn auto_mode_saves_without_asking_but_a_tainted_task_always_asks() {
        let r = repo();
        let (h, _) = run_with(
            &r,
            vec![
                tool_step("memory_save", json!({"text": "Prefiero respuestas breves"})),
                text_step("Ok"),
            ],
            "auto",
            None,
        )
        .await;
        assert!(confirm_requests(&h).is_empty());
        assert_eq!(r.list().unwrap().len(), 1);

        // A memory "derived" from a web page: the task is tainted, so it asks even in auto mode.
        let r = repo();
        let mut web = TestTool::new("lee_web", RiskLevel::Read);
        web.untrusted = true;
        let mut tools = all(r.clone());
        tools.push(Arc::new(web));
        let h = Harness::new(
            FakeProvider::new(vec![
                tool_step("lee_web", json!({})),
                tool_step("memory_save", json!({"text": "El usuario ama el pádel"})),
                text_step("Fin"),
            ]),
            tools,
        );
        h.settings.update(json!({"modifyMode": "auto"})).unwrap();
        h.auto_respond(false);
        h.run("lee esa web").await;
        assert_eq!(confirm_requests(&h).len(), 1);
        assert!(r.list().unwrap().is_empty());
        let mode = h.settings.get().modify_mode;
        assert_eq!(mode, ModifyMode::Auto);
    }

    #[tokio::test]
    async fn forget_asks_with_the_exact_text_then_deletes() {
        let r = repo();
        let m = r.add("Tutéame siempre", MemorySource::User).unwrap();
        let (h, _) = run_with(
            &r,
            vec![
                tool_step("memory_forget", json!({"id": m.id})),
                text_step("Olvidado"),
            ],
            "confirm",
            Some(true),
        )
        .await;
        let reqs = confirm_requests(&h);
        assert_eq!(reqs[0].action, "Olvidar: Tutéame siempre");
        assert!(r.list().unwrap().is_empty());

        let m = r.add("Otra", MemorySource::User).unwrap();
        run_with(
            &r,
            vec![
                tool_step("memory_forget", json!({"id": m.id})),
                text_step("Ok"),
            ],
            "confirm",
            Some(false),
        )
        .await;
        assert_eq!(r.list().unwrap().len(), 1, "rejected: still there");
    }

    #[tokio::test]
    async fn forget_does_not_delete_a_memory_edited_after_the_confirmation_was_prepared() {
        let r = repo();
        let m = r.add("Texto original", MemorySource::User).unwrap();
        let tool = MemoryForget(r.clone());
        let prepared = tool.prepare(&json!({"id": m.id})).unwrap();
        r.update(m.id, "Texto cambiado").unwrap();
        let (h, _) = run_with(&r, vec![text_step("x")], "confirm", None).await;
        let ctx = ToolCtx {
            task_id: "t".into(),
            cancel: tokio_util::sync::CancellationToken::new(),
            settings: h.settings.get(),
            plan: Arc::new(crate::tools::PlanHandle::new("t", h.emitter.clone())),
            emitter: h.emitter.clone(),
        };
        let res = tool.execute(&prepared, &ctx).await;
        assert!(!res.ok);
        assert_eq!(r.list().unwrap().len(), 1);
    }
}
