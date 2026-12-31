//! Routine tools for the agent (S23): `routine_create` (dangerous: always confirmed) and `routine_list` (read).
//! The agent cannot delete, disable or run routines: only the user does, in the Rutinas screen.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{Prepared, Tool, ToolCtx, ToolRegistry, ToolResult};
use crate::policy::ToolCategory;
use crate::routines::service::validate_routine;
use crate::routines::{RoutineInput, RoutineService, Schedule};
use crate::types::RiskLevel;

pub fn all(service: RoutineService) -> Vec<Arc<dyn Tool>> {
    vec![
        Arc::new(RoutineCreate(service.clone())),
        Arc::new(RoutineList(service)),
    ]
}

pub fn register(registry: &mut ToolRegistry, service: RoutineService) -> Result<(), String> {
    for t in all(service) {
        registry.register(t)?;
    }
    Ok(())
}

fn parse<T: for<'de> Deserialize<'de>>(input: &Value, what: &str) -> Result<T, String> {
    serde_json::from_value(input.clone())
        .map_err(|_| format!("Parámetros no válidos para «{what}»: revisa los campos y sus tipos."))
}

// ------------------------------------------------------------ routine_create

struct RoutineCreate(RoutineService);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateInput {
    name: String,
    instruction: String,
    schedule: Schedule,
}

impl Tool for RoutineCreate {
    fn name(&self) -> &str {
        "routine_create"
    }
    fn description(&self) -> &str {
        "Guarda una rutina: una instrucción que Farrx ejecutará sola con un horario (una vez, cada día, ciertos días de la semana o cada N minutos, mínimo 15). Úsala cuando el usuario pida guardar una tarea como rutina, por ejemplo «cada lunes a las 9». La instrucción debe ser completa y autosuficiente, porque se ejecutará sin el usuario delante. Se ejecuta con los mismos permisos y confirmaciones que cualquier tarea. Hora local del usuario."
    }
    // Persistent unattended automation: always confirmed, like installing (S4).
    fn level(&self) -> RiskLevel {
        RiskLevel::Dangerous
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
                "name": {"type": "string", "minLength": 1, "maxLength": 60, "description": "Nombre corto de la rutina."},
                "instruction": {"type": "string", "minLength": 1, "maxLength": 2000, "description": "Lo que Farrx debe hacer cada vez."},
                "schedule": {
                    "type": "object",
                    "description": "Horario en hora local. kind=once: at (AAAA-MM-DDTHH:MM). kind=daily: time (HH:MM). kind=weekly: days (1=lunes … 7=domingo) y time (HH:MM). kind=interval: minutes (mínimo 15).",
                    "properties": {
                        "kind": {"type": "string", "enum": ["once", "daily", "weekly", "interval"]},
                        "at": {"type": "string"},
                        "time": {"type": "string"},
                        "days": {"type": "array", "items": {"type": "integer", "minimum": 1, "maximum": 7}},
                        "minutes": {"type": "integer", "minimum": 15}
                    },
                    "required": ["kind"],
                    "additionalProperties": false
                }
            },
            "required": ["name", "instruction", "schedule"],
            "additionalProperties": false
        })
    }
    fn prepare(&self, input: &Value) -> Result<Prepared, String> {
        let parsed: CreateInput = parse(input, self.name())?;
        let valid = validate_routine(&parsed.name, &parsed.instruction, parsed.schedule)?;
        // Fail before asking the user to confirm something that cannot be saved.
        if valid.schedule.next_after(self.0.now()).is_none() {
            return Err(
                "La fecha y la hora ya pasaron: elige un momento futuro para la rutina.".into(),
            );
        }
        Ok(Prepared {
            action: format!(
                "Crear rutina «{}»: {} — {}",
                valid.name,
                valid.instruction,
                valid.schedule.describe()
            ),
            target: "Rutinas de Farrx".into(),
            targets: vec![],
            action_text: None,
            input: json!({
                "name": valid.name,
                "instruction": valid.instruction,
                "schedule": valid.schedule,
            }),
        })
    }
    fn execute<'a>(
        &'a self,
        prepared: &'a Prepared,
        _ctx: &'a ToolCtx,
    ) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let Ok(input) = serde_json::from_value::<CreateInput>(prepared.input.clone()) else {
                return ToolResult::err("Parámetros no válidos.");
            };
            let saved = self.0.save(RoutineInput {
                id: None,
                name: input.name,
                instruction: input.instruction,
                schedule: input.schedule,
                enabled: true,
            });
            match saved {
                Ok(r) => ToolResult::ok(format!(
                    "Rutina «{}» creada ({}). Próxima ejecución: {}. El usuario puede verla, desactivarla o borrarla en la pantalla Rutinas.",
                    r.name,
                    r.schedule.describe(),
                    r.next_run_at.as_deref().unwrap_or("ninguna")
                )),
                Err(e) => ToolResult::err(e),
            }
        })
    }
}

// -------------------------------------------------------------- routine_list

struct RoutineList(RoutineService);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoInput {}

impl Tool for RoutineList {
    fn name(&self) -> &str {
        "routine_list"
    }
    fn description(&self) -> &str {
        "Lista las rutinas guardadas (nombre, horario, si están activas, próxima ejecución y último resultado)."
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
        json!({"type": "object", "properties": {}, "additionalProperties": false})
    }
    fn prepare(&self, input: &Value) -> Result<Prepared, String> {
        let _: NoInput = parse(input, self.name())?;
        Ok(Prepared {
            action: "Listar rutinas".into(),
            target: "Rutinas de Farrx".into(),
            targets: vec![],
            action_text: None,
            input: json!({}),
        })
    }
    fn execute<'a>(
        &'a self,
        _prepared: &'a Prepared,
        _ctx: &'a ToolCtx,
    ) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let routines = match self.0.list() {
                Ok(r) => r,
                Err(e) => return ToolResult::err(e),
            };
            if routines.is_empty() {
                return ToolResult::ok("No hay rutinas guardadas.");
            }
            // Instructions are not listed: they are what the user (or an earlier task) wrote.
            let lines: Vec<String> = routines
                .iter()
                .map(|r| {
                    format!(
                        "- «{}»: {}; {}; próxima ejecución: {}; último resultado: {}",
                        r.name,
                        r.schedule.describe(),
                        if r.enabled { "activa" } else { "desactivada" },
                        r.next_run_at.as_deref().unwrap_or("ninguna"),
                        r.last_status.as_deref().unwrap_or("sin ejecutar"),
                    )
                })
                .collect();
            ToolResult::ok(lines.join("\n"))
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::agent::testing::*;
    use crate::routines::service::ManualClock;
    use crate::storage::{open_memory, RoutinesRepo};
    use crate::types::{AgentEvent, ModifyMode, TaskStatus};
    use chrono::NaiveDate;

    fn service() -> RoutineService {
        // Monday 2025-06-02 08:00.
        let clock = ManualClock::new(
            NaiveDate::from_ymd_opt(2025, 6, 2)
                .unwrap()
                .and_hms_opt(8, 0, 0)
                .unwrap(),
        );
        RoutineService::new(RoutinesRepo::new(open_memory().unwrap()), clock)
    }

    fn create_input() -> Value {
        json!({
            "name": "Resumen de Asana",
            "instruction": "Resume mis tareas pendientes de Asana",
            "schedule": {"kind": "weekly", "days": [1], "time": "09:00"}
        })
    }

    #[test]
    fn levels_categories_and_flags() {
        let tools = all(service());
        let create = tools.iter().find(|t| t.name() == "routine_create").unwrap();
        assert_eq!(create.level(), RiskLevel::Dangerous);
        assert_eq!(create.category(), ToolCategory::Agent);
        assert!(!create.untrusted_output());
        let list = tools.iter().find(|t| t.name() == "routine_list").unwrap();
        assert_eq!(list.level(), RiskLevel::Read);
        assert_eq!(list.category(), ToolCategory::Agent);
        // The agent can create and list, nothing else.
        let mut names: Vec<_> = tools.iter().map(|t| t.name().to_string()).collect();
        names.sort();
        assert_eq!(names, ["routine_create", "routine_list"]);
    }

    #[test]
    fn create_shows_name_instruction_and_schedule_exactly_and_has_no_targets() {
        let tool = RoutineCreate(service());
        let p = tool.prepare(&create_input()).unwrap();
        assert_eq!(
            p.action,
            "Crear rutina «Resumen de Asana»: Resume mis tareas pendientes de Asana — cada lunes a las 09:00"
        );
        assert_eq!(p.target, "Rutinas de Farrx");
        assert!(p.targets.is_empty());
    }

    #[test]
    fn create_rejects_bad_input_in_spanish() {
        let tool = RoutineCreate(service());
        let with = |patch: Value| {
            let mut v = create_input();
            for (k, val) in patch.as_object().unwrap() {
                v[k] = val.clone();
            }
            v
        };
        for bad in [
            with(json!({"name": ""})),
            with(json!({"instruction": "  "})),
            with(json!({"schedule": {"kind": "interval", "minutes": 5}})),
            with(json!({"schedule": {"kind": "daily", "time": "99:00"}})),
            with(json!({"schedule": {"kind": "weekly", "days": [], "time": "09:00"}})),
            with(json!({"schedule": {"kind": "once", "at": "2025-06-01T09:00"}})),
            with(json!({"instruction": "usa mi contraseña de gmail"})),
            with(json!({"extra": 1})),
            json!({"name": "x"}),
        ] {
            let e = tool.prepare(&bad).unwrap_err();
            assert!(!e.is_empty(), "{bad}");
        }
        assert!(tool
            .prepare(&with(
                json!({"schedule": {"kind": "interval", "minutes": 5}})
            ))
            .unwrap_err()
            .contains("15"));
    }

    #[test]
    fn list_takes_no_parameters() {
        let tool = RoutineList(service());
        assert!(tool.prepare(&json!({})).is_ok());
        assert!(tool.prepare(&json!({"x": 1})).is_err());
    }

    async fn run_with(
        svc: &RoutineService,
        steps: Vec<Step>,
        mode: ModifyMode,
        approve: Option<bool>,
    ) -> (Harness, TaskStatus) {
        let h = Harness::new(FakeProvider::new(steps), all(svc.clone()));
        h.settings
            .update(json!({"modifyMode": if mode == ModifyMode::Auto {"auto"} else {"confirm"}}))
            .unwrap();
        if let Some(a) = approve {
            h.auto_respond(a);
        }
        let (status, _) = h.run("guarda esto como rutina cada lunes a las 9").await;
        (h, status)
    }

    #[tokio::test]
    async fn create_asks_for_confirmation_showing_the_exact_action_then_saves() {
        let svc = service();
        let (h, status) = run_with(
            &svc,
            vec![
                tool_step("routine_create", create_input()),
                text_step("Listo"),
            ],
            ModifyMode::Confirm,
            Some(true),
        )
        .await;
        assert_eq!(status, TaskStatus::Completed);
        let req = h
            .emitter
            .events()
            .into_iter()
            .find_map(|e| match e {
                AgentEvent::ConfirmRequest { request } => Some(request),
                _ => None,
            })
            .expect("a confirmation was requested");
        assert_eq!(req.tool, "routine_create");
        assert_eq!(req.level, RiskLevel::Dangerous);
        assert!(req.action.contains("Resumen de Asana"));
        assert!(req.action.contains("Resume mis tareas pendientes de Asana"));
        assert!(req.action.contains("cada lunes a las 09:00"));
        let saved = svc.list().unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].next_run_at.as_deref(), Some("2025-06-02T09:00:00"));
        assert!(saved[0].enabled);
    }

    #[tokio::test]
    async fn a_rejected_create_saves_nothing() {
        let svc = service();
        let (_h, status) = run_with(
            &svc,
            vec![tool_step("routine_create", create_input()), text_step("Ok")],
            ModifyMode::Confirm,
            Some(false),
        )
        .await;
        assert_eq!(status, TaskStatus::Completed);
        assert!(svc.list().unwrap().is_empty());
    }

    #[tokio::test]
    async fn create_always_asks_even_in_auto_mode_and_after_reading_external_content() {
        // A routine is persistent unattended automation: always confirmed, like installing.
        let svc = service();
        let (h, _) = run_with(
            &svc,
            vec![
                tool_step("routine_create", create_input()),
                text_step("Listo"),
            ],
            ModifyMode::Auto,
            Some(false),
        )
        .await;
        assert!(svc.list().unwrap().is_empty(), "rejected, so nothing saved");
        assert!(h
            .emitter
            .events()
            .iter()
            .any(|e| matches!(e, AgentEvent::ConfirmRequest { request } if request.tool == "routine_create")));

        // After reading a web page (tainted) the same call needs confirmation.
        let svc = service();
        let mut web = TestTool::new("lee_web", RiskLevel::Read);
        web.untrusted = true;
        let mut tools = all(svc.clone());
        tools.push(Arc::new(web));
        let h = Harness::new(
            FakeProvider::new(vec![
                tool_step("lee_web", json!({})),
                tool_step("routine_create", create_input()),
                text_step("Fin"),
            ]),
            tools,
        );
        h.settings.update(json!({"modifyMode": "auto"})).unwrap();
        h.auto_respond(false);
        h.run("lee y guarda").await;
        assert!(h
            .emitter
            .events()
            .iter()
            .any(|e| matches!(e, AgentEvent::ConfirmRequest { request } if request.tool == "routine_create")));
        assert!(svc.list().unwrap().is_empty(), "rejected, so nothing saved");
    }

    #[tokio::test]
    async fn list_runs_without_confirmation_and_reports_routines() {
        let svc = service();
        svc.save(RoutineInput {
            id: None,
            name: "Resumen".into(),
            instruction: "Instrucción larga que no se lista".into(),
            schedule: Schedule::Daily {
                time: "09:00".into(),
            },
            enabled: true,
        })
        .unwrap();
        let (h, _) = run_with(
            &svc,
            vec![tool_step("routine_list", json!({})), text_step("Hecho")],
            ModifyMode::Confirm,
            None,
        )
        .await;
        assert!(!h
            .emitter
            .events()
            .iter()
            .any(|e| matches!(e, AgentEvent::ConfirmRequest { .. })));
        let reqs = h.provider.requests.lock().unwrap();
        let result = reqs[1]
            .messages
            .last()
            .unwrap()
            .content
            .iter()
            .find_map(|b| match b {
                crate::llm::LlmContentBlock::ToolResult { content, .. } => Some(content.clone()),
                _ => None,
            })
            .unwrap();
        assert!(result.contains("Resumen"), "{result}");
        assert!(result.contains("todos los días a las 09:00"), "{result}");
        assert!(result.contains("2025-06-02T09:00:00"), "{result}");
        assert!(!result.contains("Instrucción larga"), "{result}");
    }

    #[tokio::test]
    async fn an_empty_list_says_so() {
        let svc = service();
        let (h, _) = run_with(
            &svc,
            vec![tool_step("routine_list", json!({})), text_step("Hecho")],
            ModifyMode::Confirm,
            None,
        )
        .await;
        let reqs = h.provider.requests.lock().unwrap();
        let has = reqs[1].messages.last().unwrap().content.iter().any(|b| {
            matches!(b, crate::llm::LlmContentBlock::ToolResult { content, .. } if content.contains("No hay rutinas"))
        });
        assert!(has);
    }
}
