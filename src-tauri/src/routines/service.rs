//! Routine rules shared by the UI commands and the agent tool: validation, next-run
//! computation and persistence. Both entry points go through `RoutineService::save`.

use std::sync::{Arc, Mutex};

use chrono::{Local, NaiveDateTime, Timelike};
use serde::Deserialize;

use super::schedule::{Schedule, TS_FORMAT};
use crate::storage::RoutinesRepo;
use crate::types::{Routine, RoutineRun};
use crate::validation::validate_uuid;

pub const MAX_ROUTINES: i64 = 50;
pub const MAX_NAME_CHARS: usize = 60;
pub const MAX_INSTRUCTION_CHARS: usize = 2000;

/// Source of "now" in local wall-clock time. Injected so tests control time.
pub trait Clock: Send + Sync {
    fn now(&self) -> NaiveDateTime;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> NaiveDateTime {
        Local::now()
            .naive_local()
            .with_nanosecond(0)
            .unwrap_or_else(|| Local::now().naive_local())
    }
}

/// A clock tests move by hand.
pub struct ManualClock(Mutex<NaiveDateTime>);

impl ManualClock {
    pub fn new(at: NaiveDateTime) -> Arc<Self> {
        Arc::new(Self(Mutex::new(at)))
    }
    pub fn set(&self, at: NaiveDateTime) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = at;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> NaiveDateTime {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// What the UI sends to `routines_save` and the agent to `routine_create`.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RoutineInput {
    /// Present when editing.
    pub id: Option<String>,
    pub name: String,
    pub instruction: String,
    pub schedule: Schedule,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

/// A routine input after validation.
#[derive(Debug, Clone)]
pub struct ValidRoutine {
    pub name: String,
    pub instruction: String,
    pub schedule: Schedule,
}

fn bounded(label: &str, raw: &str, max: usize) -> Result<String, String> {
    let t = raw.trim();
    let n = t.chars().count();
    if n == 0 || n > max {
        return Err(format!("«{label}» debe tener entre 1 y {max} caracteres."));
    }
    if t.chars().any(|c| c.is_control() && c != '\n') {
        return Err(format!(
            "«{label}» no puede contener caracteres de control."
        ));
    }
    Ok(t.to_string())
}

/// Validates name, instruction and schedule. Confidential data is refused (S9).
pub fn validate_routine(
    name: &str,
    instruction: &str,
    schedule: Schedule,
) -> Result<ValidRoutine, String> {
    let name = bounded("Nombre", name, MAX_NAME_CHARS)?;
    let instruction = bounded("Instrucción", instruction, MAX_INSTRUCTION_CHARS)?;
    if name.contains('\n') {
        return Err("«Nombre» no puede tener varias líneas.".into());
    }
    crate::memory::refuse_secrets(&instruction)?;
    crate::memory::refuse_secrets(&name)?;
    Ok(ValidRoutine {
        name,
        instruction,
        schedule: schedule.validated()?,
    })
}

#[derive(Clone)]
pub struct RoutineService {
    repo: RoutinesRepo,
    clock: Arc<dyn Clock>,
}

impl RoutineService {
    pub fn new(repo: RoutinesRepo, clock: Arc<dyn Clock>) -> Self {
        Self { repo, clock }
    }

    pub fn repo(&self) -> &RoutinesRepo {
        &self.repo
    }

    pub fn now(&self) -> NaiveDateTime {
        self.clock.now()
    }

    pub fn list(&self) -> Result<Vec<Routine>, String> {
        self.repo.list().map_err(|e| e.to_string())
    }

    /// Creates (no id) or edits (id) a routine and computes its next run.
    pub fn save(&self, input: RoutineInput) -> Result<Routine, String> {
        let valid = validate_routine(&input.name, &input.instruction, input.schedule)?;
        let now = self.clock.now();
        let next = if input.enabled {
            let next = valid.schedule.next_after(now);
            if next.is_none() {
                return Err(PAST_ONCE.into());
            }
            next
        } else {
            None
        };
        let db = |e: crate::storage::StorageError| e.to_string();
        match input.id {
            Some(id) => {
                validate_uuid(&id)?;
                let old = self
                    .repo
                    .get(&id)
                    .map_err(db)?
                    .ok_or("Esa rutina no existe.")?;
                let updated = Routine {
                    name: valid.name,
                    instruction: valid.instruction,
                    schedule: valid.schedule,
                    enabled: input.enabled,
                    updated_at: ts(now),
                    next_run_at: next.map(ts),
                    ..old
                };
                self.repo.update(&updated).map_err(db)?;
                Ok(updated)
            }
            None => {
                if self.repo.count().map_err(db)? >= MAX_ROUTINES {
                    return Err(format!(
                        "Ya hay {MAX_ROUTINES} rutinas. Borra alguna antes de crear otra."
                    ));
                }
                let routine = Routine {
                    id: uuid::Uuid::new_v4().to_string(),
                    name: valid.name,
                    instruction: valid.instruction,
                    schedule: valid.schedule,
                    enabled: input.enabled,
                    created_at: ts(now),
                    updated_at: ts(now),
                    last_run_at: None,
                    last_status: None,
                    next_run_at: next.map(ts),
                };
                self.repo.insert(&routine).map_err(db)?;
                Ok(routine)
            }
        }
    }

    pub fn delete(&self, id: &str) -> Result<(), String> {
        validate_uuid(id)?;
        if self.repo.delete(id).map_err(|e| e.to_string())? {
            Ok(())
        } else {
            Err(NOT_FOUND.into())
        }
    }

    /// Enabling recomputes the next run from now; disabling clears it.
    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<Routine, String> {
        validate_uuid(id)?;
        let db = |e: crate::storage::StorageError| e.to_string();
        let mut routine = self.repo.get(id).map_err(db)?.ok_or(NOT_FOUND)?;
        let now = self.clock.now();
        let next = if enabled {
            Some(routine.schedule.next_after(now).ok_or(PAST_ONCE)?)
        } else {
            None
        };
        routine.enabled = enabled;
        routine.next_run_at = next.map(ts);
        routine.updated_at = ts(now);
        self.repo
            .set_enabled(
                id,
                enabled,
                routine.next_run_at.as_deref(),
                &routine.updated_at,
            )
            .map_err(db)?;
        Ok(routine)
    }

    pub fn history(&self, id: &str, limit: i64) -> Result<Vec<RoutineRun>, String> {
        validate_uuid(id)?;
        let db = |e: crate::storage::StorageError| e.to_string();
        self.repo.get(id).map_err(db)?.ok_or(NOT_FOUND)?;
        self.repo.runs(id, limit.clamp(1, 100)).map_err(db)
    }
}

const NOT_FOUND: &str = "Esa rutina no existe.";
const PAST_ONCE: &str =
    "La fecha y la hora ya pasaron: elige un momento futuro o deja la rutina desactivada.";

pub fn ts(t: NaiveDateTime) -> String {
    t.format(TS_FORMAT).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::open_memory;
    use chrono::NaiveDate;

    pub(crate) fn dt(y: i32, m: u32, d: u32, h: u32, mi: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, m, d)
            .unwrap()
            .and_hms_opt(h, mi, 0)
            .unwrap()
    }

    fn service() -> (RoutineService, Arc<ManualClock>) {
        let clock = ManualClock::new(dt(2025, 6, 2, 8, 0)); // a Monday
        let svc = RoutineService::new(RoutinesRepo::new(open_memory().unwrap()), clock.clone());
        (svc, clock)
    }

    fn input(name: &str, schedule: Schedule) -> RoutineInput {
        RoutineInput {
            id: None,
            name: name.into(),
            instruction: "Resume mis tareas de Asana".into(),
            schedule,
            enabled: true,
        }
    }

    fn daily(t: &str) -> Schedule {
        Schedule::Daily { time: t.into() }
    }

    #[test]
    fn saving_computes_the_next_run_in_local_time() {
        let (svc, _) = service();
        let r = svc.save(input("  Resumen  ", daily("9:00"))).unwrap();
        assert_eq!(r.name, "Resumen");
        assert_eq!(r.schedule, daily("09:00"));
        assert_eq!(r.next_run_at.as_deref(), Some("2025-06-02T09:00:00"));
        assert!(r.enabled);
        assert_eq!(r.last_status, None);
        assert_eq!(svc.list().unwrap(), [r]);
    }

    #[test]
    fn weekly_and_interval_next_runs() {
        let (svc, _) = service();
        let w = svc
            .save(input(
                "Lunes",
                Schedule::Weekly {
                    days: vec![1],
                    time: "09:00".into(),
                },
            ))
            .unwrap();
        assert_eq!(w.next_run_at.as_deref(), Some("2025-06-02T09:00:00"));
        let i = svc
            .save(input("Cada rato", Schedule::Interval { minutes: 30 }))
            .unwrap();
        assert_eq!(i.next_run_at.as_deref(), Some("2025-06-02T08:30:00"));
    }

    #[test]
    fn invalid_inputs_are_rejected_and_nothing_is_stored() {
        let (svc, _) = service();
        let bad: Vec<RoutineInput> = vec![
            input("", daily("09:00")),
            input("   ", daily("09:00")),
            input(&"n".repeat(MAX_NAME_CHARS + 1), daily("09:00")),
            input("a\nb", daily("09:00")),
            input("Ok", daily("25:00")),
            input("Ok", Schedule::Interval { minutes: 5 }),
            input(
                "Ok",
                Schedule::Weekly {
                    days: vec![],
                    time: "09:00".into(),
                },
            ),
            input(
                "Ok",
                Schedule::Once {
                    at: "2025-06-02T07:59".into(),
                },
            ),
            RoutineInput {
                instruction: "  ".into(),
                ..input("Ok", daily("09:00"))
            },
            RoutineInput {
                instruction: "x".repeat(MAX_INSTRUCTION_CHARS + 1),
                ..input("Ok", daily("09:00"))
            },
            RoutineInput {
                instruction: "Entra con mi contraseña hunter2".into(),
                ..input("Ok", daily("09:00"))
            },
        ];
        for b in bad {
            assert!(svc.save(b.clone()).is_err(), "{b:?}");
        }
        assert!(svc.list().unwrap().is_empty());
        assert!(svc
            .save(input("Ok", Schedule::Interval { minutes: 14 }))
            .unwrap_err()
            .contains("15"));
        assert!(svc
            .save(input(
                "Ok",
                Schedule::Once {
                    at: "2025-06-02T07:59".into()
                }
            ))
            .unwrap_err()
            .contains("pasaron"));
    }

    #[test]
    fn a_past_once_may_be_saved_when_disabled() {
        let (svc, _) = service();
        let r = svc
            .save(RoutineInput {
                enabled: false,
                ..input(
                    "Vieja",
                    Schedule::Once {
                        at: "2025-01-01T09:00".into(),
                    },
                )
            })
            .unwrap();
        assert!(!r.enabled);
        assert_eq!(r.next_run_at, None);
    }

    #[test]
    fn the_number_of_routines_is_capped() {
        let (svc, _) = service();
        for i in 0..MAX_ROUTINES {
            svc.save(input(&format!("R{i}"), daily("09:00"))).unwrap();
        }
        let e = svc.save(input("Una más", daily("09:00"))).unwrap_err();
        assert!(e.contains("50"), "{e}");
        assert_eq!(svc.list().unwrap().len() as i64, MAX_ROUTINES);
    }

    #[test]
    fn editing_keeps_history_fields_and_recomputes_the_next_run() {
        let (svc, _) = service();
        let r = svc.save(input("Uno", daily("09:00"))).unwrap();
        svc.repo()
            .set_last(&r.id, Some("2025-06-01T09:00:00"), "completada")
            .unwrap();
        let edited = svc
            .save(RoutineInput {
                id: Some(r.id.clone()),
                name: "Dos".into(),
                instruction: "Otra cosa".into(),
                schedule: daily("07:00"),
                enabled: true,
            })
            .unwrap();
        assert_eq!(edited.id, r.id);
        assert_eq!(edited.name, "Dos");
        assert_eq!(edited.created_at, r.created_at);
        assert_eq!(edited.last_status.as_deref(), Some("completada"));
        assert_eq!(edited.next_run_at.as_deref(), Some("2025-06-03T07:00:00"));
        assert_eq!(svc.list().unwrap().len(), 1);
        let missing = svc.save(RoutineInput {
            id: Some("00000000-0000-4000-8000-000000000000".into()),
            ..input("x", daily("09:00"))
        });
        assert!(missing.unwrap_err().contains("no existe"));
    }

    #[test]
    fn enable_and_disable() {
        let (svc, clock) = service();
        let r = svc.save(input("Uno", daily("09:00"))).unwrap();
        let off = svc.set_enabled(&r.id, false).unwrap();
        assert!(!off.enabled);
        assert_eq!(off.next_run_at, None);
        clock.set(dt(2025, 6, 2, 10, 0));
        let on = svc.set_enabled(&r.id, true).unwrap();
        assert!(on.enabled);
        assert_eq!(on.next_run_at.as_deref(), Some("2025-06-03T09:00:00"));
        assert!(svc
            .set_enabled("00000000-0000-4000-8000-000000000000", true)
            .is_err());
    }

    #[test]
    fn enabling_a_finished_once_routine_asks_for_a_new_date() {
        let (svc, _) = service();
        let r = svc
            .save(RoutineInput {
                enabled: false,
                ..input(
                    "Vieja",
                    Schedule::Once {
                        at: "2025-01-01T09:00".into(),
                    },
                )
            })
            .unwrap();
        let e = svc.set_enabled(&r.id, true).unwrap_err();
        assert!(e.contains("pasaron") || e.contains("pasó"), "{e}");
        assert!(!svc.list().unwrap()[0].enabled);
    }

    #[test]
    fn delete_removes_the_routine_and_its_history() {
        let (svc, _) = service();
        let r = svc.save(input("Uno", daily("09:00"))).unwrap();
        svc.repo()
            .add_run(&r.id, "2025-06-02T09:00:00", None, "completada", None, None)
            .unwrap();
        assert_eq!(svc.history(&r.id, 10).unwrap().len(), 1);
        svc.delete(&r.id).unwrap();
        assert!(svc.list().unwrap().is_empty());
        assert!(svc.delete(&r.id).unwrap_err().contains("no existe"));
        assert!(svc.history(&r.id, 10).unwrap_err().contains("no existe"));
    }

    #[test]
    fn input_json_rejects_unknown_fields_and_defaults_to_enabled() {
        let ok: RoutineInput = serde_json::from_value(serde_json::json!({
            "name": "a", "instruction": "b", "schedule": {"kind": "daily", "time": "09:00"}
        }))
        .unwrap();
        assert!(ok.enabled && ok.id.is_none());
        assert!(serde_json::from_value::<RoutineInput>(serde_json::json!({
            "name": "a", "instruction": "b", "schedule": {"kind": "daily", "time": "09:00"}, "x": 1
        }))
        .is_err());
    }
}
