//! The routine scheduler: wakes every 30 s, queues due routines and starts them one at a
//! time through the same `AgentRunner` the chat uses (same policy, confirmations and limits).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use chrono::{Duration, NaiveDateTime};
use serde::Serialize;

use super::schedule::TS_FORMAT;
use super::service::{ts, RoutineService};
use crate::agent::redact::redact;
use crate::agent::AgentRunner;
use crate::storage::ConversationsRepo;
use crate::types::{ChatRole, Routine, TaskStatus};
use crate::validation::validate_uuid;

/// How often the scheduler looks for due routines.
pub const TICK: std::time::Duration = std::time::Duration::from_secs(30);
/// A run later than this after its time is "perdida" instead of being started: the PC was off
/// or asleep, and old runs are never replayed.
pub const GRACE_MINUTES: i64 = 2;

pub fn grace() -> Duration {
    Duration::minutes(GRACE_MINUTES)
}

/// What `run_now` did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RunNowState {
    /// Started right away.
    Started,
    /// Another task is running (or this one is already waiting): it starts when it is its turn.
    Queued,
}

#[derive(Debug, Clone, Serialize)]
pub struct RunNowResult {
    pub state: RunNowState,
}

enum Launch {
    Started,
    /// Another task got the runner first: keep it queued.
    Busy,
    Failed,
}

/// Spanish status code stored in the history and shown in the UI.
pub fn status_label(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Running => "en_curso",
        TaskStatus::Completed => "completada",
        TaskStatus::WaitingUser => "esperando",
        TaskStatus::Stopped => "detenida",
        TaskStatus::Failed => "fallida",
        TaskStatus::LimitReached => "limite",
    }
}

struct Queued {
    id: String,
    /// Started by the user from the UI: runs even if the routine is disabled.
    manual: bool,
}

pub struct Scheduler {
    pub(crate) service: RoutineService,
    pub(crate) runner: Arc<AgentRunner>,
    pub(crate) conversations: ConversationsRepo,
    queue: Mutex<VecDeque<Queued>>,
    /// Id of the routine whose task is in flight.
    running: Mutex<Option<String>>,
}

impl Scheduler {
    pub fn new(
        service: RoutineService,
        runner: Arc<AgentRunner>,
        conversations: ConversationsRepo,
    ) -> Arc<Self> {
        Arc::new(Self {
            service,
            runner,
            conversations,
            queue: Mutex::new(VecDeque::new()),
            running: Mutex::new(None),
        })
    }

    fn db_err(e: crate::storage::StorageError) -> String {
        e.to_string()
    }

    /// Records a run that did not happen because Farrx was off or the PC asleep.
    fn mark_missed(&self, routine: &Routine, scheduled: &str, now: NaiveDateTime) {
        let repo = self.service.repo();
        let _ = repo.add_run(
            &routine.id,
            scheduled,
            Some(&ts(now)),
            "perdida",
            None,
            Some("Perdida: Farrx estaba apagado o el equipo en reposo a la hora programada. No se ejecutó después."),
        );
        let _ = repo.set_last(&routine.id, None, "perdida");
    }

    fn advance(&self, routine: &Routine, now: NaiveDateTime) {
        let next = routine.schedule.next_after(now).map(ts);
        let _ = self
            .service
            .repo()
            .set_next_run(&routine.id, next.as_deref());
    }

    fn lateness(next: &str, now: NaiveDateTime) -> Duration {
        NaiveDateTime::parse_from_str(next, TS_FORMAT)
            .map(|at| now - at)
            .unwrap_or_else(|_| Duration::zero())
    }

    /// On startup: runs that were due while Farrx was off are marked "perdida", never replayed,
    /// and the next run is scheduled. A run only a little late (see [`GRACE_MINUTES`]) is left
    /// for the first tick, which starts it.
    pub fn sweep_missed(&self) {
        let now = self.service.now();
        let Ok(routines) = self.service.repo().list() else {
            return;
        };
        for r in routines.iter().filter(|r| r.enabled) {
            match r.next_run_at.as_deref() {
                Some(next) if Self::lateness(next, now) > grace() => {
                    self.mark_missed(r, next, now);
                    self.advance(r, now);
                }
                None => self.advance(r, now),
                Some(_) => {}
            }
        }
    }

    fn enqueue(&self, id: &str, manual: bool) -> bool {
        if self
            .running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_deref()
            == Some(id)
        {
            return false;
        }
        let mut q = self.queue.lock().unwrap_or_else(|e| e.into_inner());
        if q.iter().any(|x| x.id == id) {
            return false;
        }
        q.push_back(Queued {
            id: id.to_string(),
            manual,
        });
        true
    }

    /// One pass: queue what is due (or mark it "perdida" when too late) and start the next
    /// queued routine when nothing else is running.
    pub fn tick(self: &Arc<Self>) {
        let now = self.service.now();
        if let Ok(due) = self.service.repo().due(&ts(now)) {
            for r in due {
                let scheduled = r.next_run_at.clone().unwrap_or_default();
                // Advance first, so the same run is never queued twice.
                self.advance(&r, now);
                if Self::lateness(&scheduled, now) > grace() {
                    self.mark_missed(&r, &scheduled, now);
                } else {
                    self.enqueue(&r.id, false);
                }
            }
        }
        self.dispatch();
    }

    /// Queues a routine on user request and starts it if nothing else is running.
    pub fn run_now(self: &Arc<Self>, id: &str) -> Result<RunNowResult, String> {
        validate_uuid(id)?;
        self.service
            .repo()
            .get(id)
            .map_err(Self::db_err)?
            .ok_or("Esa rutina no existe.")?;
        if self
            .running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_deref()
            == Some(id)
        {
            return Err("Esta rutina ya se está ejecutando.".into());
        }
        self.enqueue(id, true);
        self.dispatch();
        let started = self
            .running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_deref()
            == Some(id);
        Ok(RunNowResult {
            state: if started {
                RunNowState::Started
            } else {
                RunNowState::Queued
            },
        })
    }

    /// Drops everything that is waiting (the stop button).
    pub fn clear_queue(&self) {
        self.queue.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// Starts the head of the queue when the runner is free.
    fn dispatch(self: &Arc<Self>) {
        // Held while launching, so two callers cannot both start a routine.
        let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if running.is_some() || self.runner.is_running() {
                return;
            }
            let next = self
                .queue
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .pop_front();
            let Some(item) = next else { return };
            let Ok(Some(routine)) = self.service.repo().get(&item.id) else {
                continue;
            };
            if !item.manual && !routine.enabled {
                continue;
            }
            match self.launch(&routine) {
                Launch::Started => {
                    *running = Some(routine.id);
                    return;
                }
                Launch::Busy => {
                    self.queue
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .push_front(item);
                    return;
                }
                Launch::Failed => {}
            }
        }
    }

    fn conversation_for(&self, routine: &Routine) -> Result<String, String> {
        let repo = self.service.repo();
        if let Some(id) = repo.conversation_id(&routine.id).map_err(Self::db_err)? {
            if self.conversations.exists(&id).map_err(Self::db_err)? {
                return Ok(id);
            }
        }
        let id = self
            .conversations
            .create(&format!("Rutina: {}", routine.name))
            .map_err(Self::db_err)?;
        repo.set_conversation(&routine.id, &id)
            .map_err(Self::db_err)?;
        Ok(id)
    }

    fn record_failure(&self, routine: &Routine, now: &str, why: &str) {
        let repo = self.service.repo();
        let _ = repo.add_run(&routine.id, now, Some(now), "fallida", None, Some(why));
        let _ = repo.set_last(&routine.id, Some(now), "fallida");
    }

    fn launch(self: &Arc<Self>, routine: &Routine) -> Launch {
        let now = ts(self.service.now());
        let conversation = match self.conversation_for(routine) {
            Ok(c) => c,
            Err(e) => {
                self.record_failure(routine, &now, &e);
                return Launch::Failed;
            }
        };
        match self
            .runner
            .start_observed(Some(conversation.clone()), &routine.instruction)
        {
            Ok((started, outcome)) => {
                let repo = self.service.repo();
                let run_id = repo
                    .add_run(
                        &routine.id,
                        &now,
                        None,
                        "en_curso",
                        Some(&started.task_id),
                        None,
                    )
                    .ok();
                let _ = repo.set_last(&routine.id, Some(&now), "en_curso");
                let this = self.clone();
                let id = routine.id.clone();
                tokio::spawn(async move {
                    let (status, message) = outcome.await.unwrap_or((
                        TaskStatus::Failed,
                        "La tarea se interrumpió de forma inesperada.".to_string(),
                    ));
                    this.finish(&id, run_id, &conversation, status, &message);
                });
                Launch::Started
            }
            Err(e) => {
                if self.runner.is_running() {
                    Launch::Busy
                } else {
                    self.record_failure(routine, &now, &e);
                    Launch::Failed
                }
            }
        }
    }

    /// What the routine answered, for the history; falls back to the task message.
    fn summary(&self, conversation: &str, message: &str) -> String {
        let last = self
            .conversations
            .list_view(conversation)
            .ok()
            .and_then(|v| v.into_iter().rev().find(|m| m.role == ChatRole::Assistant))
            .map(|m| m.text)
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| message.to_string());
        let clipped: String = last.chars().take(300).collect();
        redact(clipped.trim())
    }

    fn finish(
        self: &Arc<Self>,
        id: &str,
        run_id: Option<i64>,
        conversation: &str,
        status: TaskStatus,
        message: &str,
    ) {
        let repo = self.service.repo();
        let label = status_label(status);
        let summary = self.summary(conversation, message);
        if let Some(run_id) = run_id {
            let _ = repo.finish_run(run_id, &ts(self.service.now()), label, Some(&summary));
        }
        let _ = repo.set_last(id, None, label);
        *self.running.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.dispatch();
    }

    pub fn queued_ids(&self) -> Vec<String> {
        self.queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|q| q.id.clone())
            .collect()
    }

    /// The scheduler loop (started once in `setup`).
    pub async fn run(self: Arc<Self>) {
        self.sweep_missed();
        let mut interval = tokio::time::interval(TICK);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            self.tick();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration as StdDuration;

    use serde_json::json;

    use super::*;
    use crate::agent::testing::*;
    use crate::llm::LlmContentBlock;
    use crate::policy::ToolCategory;
    use crate::routines::schedule::Schedule;
    use crate::routines::service::{ManualClock, RoutineInput};
    use crate::storage::{open_memory, RoutinesRepo};
    use crate::tools::Tool;
    use crate::types::{ChatRole, RiskLevel, Routine};
    use chrono::{NaiveDate, NaiveDateTime};

    fn dt(d: u32, h: u32, m: u32, s: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2025, 6, d)
            .unwrap()
            .and_hms_opt(h, m, s)
            .unwrap()
    }

    struct Fixture {
        h: Harness,
        clock: Arc<ManualClock>,
        service: RoutineService,
        scheduler: Arc<Scheduler>,
    }

    /// Monday 2025-06-02 08:00 is "now".
    fn fixture_with(
        provider: Arc<FakeProvider>,
        tools: Vec<Arc<dyn Tool>>,
        timeout_ms: u64,
    ) -> Fixture {
        let h =
            Harness::with_confirm_timeout(provider, tools, StdDuration::from_millis(timeout_ms));
        let clock = ManualClock::new(dt(2, 8, 0, 0));
        let service = RoutineService::new(RoutinesRepo::new(open_memory().unwrap()), clock.clone());
        let scheduler = Scheduler::new(service.clone(), h.runner.clone(), h.conversations.clone());
        Fixture {
            h,
            clock,
            service,
            scheduler,
        }
    }

    fn fixture(provider: Arc<FakeProvider>) -> Fixture {
        fixture_with(provider, vec![], 30_000)
    }

    fn add(f: &Fixture, name: &str, instruction: &str, time: &str) -> Routine {
        f.service
            .save(RoutineInput {
                id: None,
                name: name.into(),
                instruction: instruction.into(),
                schedule: Schedule::Daily { time: time.into() },
                enabled: true,
            })
            .unwrap()
    }

    async fn wait_for(f: &Fixture, id: &str, status: &str) -> Routine {
        for _ in 0..600 {
            let r = f.service.repo().get(id).unwrap().unwrap();
            if r.last_status.as_deref() == Some(status) {
                return r;
            }
            tokio::time::sleep(StdDuration::from_millis(5)).await;
        }
        panic!(
            "routine never reached {status}: {:?}",
            f.service.repo().get(id).unwrap()
        );
    }

    fn user_texts(f: &Fixture) -> Vec<String> {
        f.h.provider
            .requests
            .lock()
            .unwrap()
            .iter()
            .map(|r| {
                r.messages
                    .iter()
                    .rev()
                    .find_map(|m| {
                        m.content.iter().find_map(|b| match b {
                            LlmContentBlock::Text { text }
                                if m.role == crate::llm::LlmRole::User =>
                            {
                                Some(text.clone())
                            }
                            _ => None,
                        })
                    })
                    .unwrap_or_default()
            })
            .collect()
    }

    #[tokio::test]
    async fn nothing_starts_before_the_scheduled_time() {
        let f = fixture(FakeProvider::new(vec![]));
        add(&f, "Resumen", "Resume mis tareas", "09:00");
        f.clock.set(dt(2, 8, 59, 50));
        f.scheduler.tick();
        assert_eq!(f.h.provider.calls(), 0);
        assert!(!f.h.runner.is_running());
        assert!(f.scheduler.queued_ids().is_empty());
    }

    #[tokio::test]
    async fn a_due_routine_runs_through_the_runner_in_its_own_conversation() {
        let f = fixture(FakeProvider::new(vec![text_step("Aquí está tu resumen.")]));
        let r = add(&f, "Resumen", "Resume mis tareas", "09:00");
        f.clock.set(dt(2, 9, 0, 10));
        f.scheduler.tick();
        let done = wait_for(&f, &r.id, "completada").await;
        // It went through the agent loop with the routine's instruction.
        assert_eq!(user_texts(&f), ["Resume mis tareas"]);
        // Own conversation titled "Rutina: <name>", holding the instruction and the answer.
        let convs = f.h.conversations.list().unwrap();
        assert_eq!(convs.len(), 1);
        assert_eq!(convs[0].title, "Rutina: Resumen");
        let view = f.h.conversations.list_view(&convs[0].id).unwrap();
        assert_eq!(view[0].role, ChatRole::User);
        assert_eq!(view[0].text, "Resume mis tareas");
        assert_eq!(view[1].text, "Aquí está tu resumen.");
        // Bookkeeping: last run, next run tomorrow, one history row with the task id and summary.
        assert_eq!(done.last_run_at.as_deref(), Some("2025-06-02T09:00:10"));
        assert_eq!(done.next_run_at.as_deref(), Some("2025-06-03T09:00:00"));
        let runs = f.service.history(&r.id, 10).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].status, "completada");
        assert!(runs[0].task_id.is_some());
        assert!(runs[0].finished_at.is_some());
        assert_eq!(runs[0].summary.as_deref(), Some("Aquí está tu resumen."));
        // The task shows in the audit log like any other.
        let audit = f.h.audit.list(50, 0).unwrap();
        assert!(audit.iter().any(|e| e.action == "Tarea iniciada"));
        // A second tick at the same time does not run it again.
        f.scheduler.tick();
        tokio::time::sleep(StdDuration::from_millis(50)).await;
        assert_eq!(f.h.provider.calls(), 1);
    }

    #[tokio::test]
    async fn every_run_of_a_routine_reuses_its_conversation() {
        let f = fixture(FakeProvider::new(vec![text_step("uno"), text_step("dos")]));
        let r = add(&f, "Resumen", "Resume", "09:00");
        f.clock.set(dt(2, 9, 0, 5));
        f.scheduler.tick();
        wait_for(&f, &r.id, "completada").await;
        f.clock.set(dt(3, 9, 0, 5));
        f.scheduler.tick();
        for _ in 0..600 {
            if f.h.provider.calls() == 2 && !f.h.runner.is_running() {
                break;
            }
            tokio::time::sleep(StdDuration::from_millis(5)).await;
        }
        assert_eq!(f.h.conversations.list().unwrap().len(), 1);
        assert_eq!(f.service.history(&r.id, 10).unwrap().len(), 2);
    }

    #[tokio::test]
    async fn due_routines_queue_while_a_task_runs_in_fifo_order_without_duplicates() {
        let provider = FakeProvider::new(vec![
            Step::Hang {
                delta: "trabajando".into(),
            },
            text_step("a"),
            text_step("b"),
        ]);
        let f = fixture(provider);
        let first = add(&f, "Primera", "haz A", "09:00");
        let second = add(&f, "Segunda", "haz B", "09:01");
        // A chat task is running.
        f.h.runner.start(None, "tarea del chat").unwrap();
        f.h.provider.started.notified().await;

        f.clock.set(dt(2, 9, 1, 30));
        f.scheduler.tick();
        assert_eq!(
            f.scheduler.queued_ids(),
            [first.id.clone(), second.id.clone()]
        );
        assert_eq!(f.h.provider.calls(), 1, "nothing started while busy");
        // More ticks never duplicate entries.
        f.scheduler.tick();
        f.scheduler.tick();
        assert_eq!(f.scheduler.queued_ids().len(), 2);

        // The chat task ends; the next tick starts the queue head, the other follows.
        f.h.runner.stop();
        f.h.wait_finished().await;
        f.scheduler.tick();
        wait_for(&f, &first.id, "completada").await;
        wait_for(&f, &second.id, "completada").await;
        let texts = user_texts(&f);
        assert_eq!(texts[1..], ["haz A", "haz B"]);
        assert!(f.scheduler.queued_ids().is_empty());
    }

    #[tokio::test]
    async fn runs_missed_while_off_are_marked_perdida_not_replayed() {
        let f = fixture(FakeProvider::new(vec![]));
        let r = add(&f, "Diaria", "haz algo", "09:00");
        // The PC was off for three days.
        f.clock.set(dt(5, 12, 0, 0));
        f.scheduler.sweep_missed();
        f.scheduler.tick();
        assert_eq!(f.h.provider.calls(), 0, "old runs are not replayed");
        let after = f.service.repo().get(&r.id).unwrap().unwrap();
        assert_eq!(after.last_status.as_deref(), Some("perdida"));
        assert_eq!(after.next_run_at.as_deref(), Some("2025-06-06T09:00:00"));
        assert_eq!(after.last_run_at, None, "it never ran");
        let runs = f.service.history(&r.id, 10).unwrap();
        assert_eq!(runs.len(), 1, "one entry however many runs were missed");
        assert_eq!(runs[0].status, "perdida");
        assert_eq!(runs[0].started_at, "2025-06-02T09:00:00");
        assert!(runs[0].task_id.is_none());
        // Sweeping again changes nothing.
        f.scheduler.sweep_missed();
        assert_eq!(f.service.history(&r.id, 10).unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_run_only_slightly_late_still_starts() {
        let f = fixture(FakeProvider::new(vec![text_step("hecho")]));
        let r = add(&f, "Diaria", "haz algo", "09:00");
        f.clock.set(dt(2, 9, 1, 30)); // Farrx started 90 s after the scheduled time
        f.scheduler.sweep_missed();
        assert!(f.service.history(&r.id, 10).unwrap().is_empty());
        f.scheduler.tick();
        wait_for(&f, &r.id, "completada").await;
    }

    #[tokio::test]
    async fn a_tick_far_after_the_time_marks_it_perdida_instead_of_starting() {
        // The PC slept through the run and woke up with Farrx still open.
        let f = fixture(FakeProvider::new(vec![]));
        let r = add(&f, "Diaria", "haz algo", "09:00");
        f.clock.set(dt(2, 11, 0, 0));
        f.scheduler.tick();
        assert_eq!(f.h.provider.calls(), 0);
        assert_eq!(
            f.service
                .repo()
                .get(&r.id)
                .unwrap()
                .unwrap()
                .last_status
                .as_deref(),
            Some("perdida")
        );
    }

    #[tokio::test]
    async fn disabled_routines_never_run_on_schedule() {
        let f = fixture(FakeProvider::new(vec![]));
        let r = add(&f, "Diaria", "haz algo", "09:00");
        f.service.set_enabled(&r.id, false).unwrap();
        f.clock.set(dt(2, 9, 0, 10));
        f.scheduler.tick();
        assert_eq!(f.h.provider.calls(), 0);
    }

    #[tokio::test]
    async fn a_once_routine_runs_once_and_has_no_next_run() {
        let f = fixture(FakeProvider::new(vec![text_step("ok")]));
        let r = f
            .service
            .save(RoutineInput {
                id: None,
                name: "Única".into(),
                instruction: "haz algo".into(),
                schedule: Schedule::Once {
                    at: "2025-06-02T09:00".into(),
                },
                enabled: true,
            })
            .unwrap();
        f.clock.set(dt(2, 9, 0, 5));
        f.scheduler.tick();
        let done = wait_for(&f, &r.id, "completada").await;
        assert_eq!(done.next_run_at, None);
        f.clock.set(dt(3, 9, 0, 5));
        f.scheduler.tick();
        assert_eq!(f.h.provider.calls(), 1);
    }

    #[tokio::test]
    async fn a_routine_step_that_needs_confirmation_is_never_auto_approved() {
        let mut danger = TestTool::new("borra_algo", RiskLevel::Dangerous);
        danger.category = ToolCategory::Agent;
        let danger = Arc::new(danger);
        let provider = FakeProvider::new(vec![
            tool_step("borra_algo", json!({})),
            text_step("No pude borrar: el usuario no confirmó."),
        ]);
        // The broker times out fast; nobody answers the confirmation.
        let f = fixture_with(provider, vec![danger.clone()], 150);
        let r = add(&f, "Limpieza", "Borra lo viejo", "09:00");
        f.clock.set(dt(2, 9, 0, 5));
        f.scheduler.tick();
        wait_for(&f, &r.id, "completada").await;
        assert_eq!(danger.runs(), 0, "the tool must not have run");
        // A confirmation was requested (and shown to the user), then rejected on timeout.
        assert!(f
            .h
            .emitter
            .events()
            .iter()
            .any(|e| matches!(e, crate::types::AgentEvent::ConfirmRequest { request } if request.tool == "borra_algo")));
        let audit = f.h.tool_audit();
        assert!(audit
            .iter()
            .any(|e| e.decision == crate::types::AuditDecision::Rejected));
        assert!(!audit
            .iter()
            .any(|e| e.decision == crate::types::AuditDecision::Confirmed));
        assert_eq!(f.h.broker.pending_count(), 0);
    }

    #[tokio::test]
    async fn the_stop_button_stops_a_routine_task_and_clears_the_queue() {
        let provider = FakeProvider::new(vec![Step::Hang {
            delta: "trabajando".into(),
        }]);
        let f = fixture(provider);
        let first = add(&f, "Primera", "haz A", "09:00");
        let second = add(&f, "Segunda", "haz B", "09:00");
        f.clock.set(dt(2, 9, 0, 5));
        f.scheduler.tick();
        f.h.provider.started.notified().await;
        assert!(f.h.runner.is_running());
        assert_eq!(f.scheduler.queued_ids(), vec![second.id.clone()]);
        f.h.runner.stop();
        f.scheduler.clear_queue();
        wait_for(&f, &first.id, "detenida").await;
        assert!(f.scheduler.queued_ids().is_empty());
        f.scheduler.tick();
        assert_eq!(f.h.provider.calls(), 1, "the cleared routine did not start");
        let runs = f.service.history(&first.id, 10).unwrap();
        assert_eq!(runs[0].status, "detenida");
    }

    #[tokio::test]
    async fn run_now_starts_or_queues_and_never_duplicates() {
        let provider = FakeProvider::new(vec![
            Step::Hang {
                delta: "trabajando".into(),
            },
            text_step("listo"),
        ]);
        let f = fixture(provider);
        let a = add(&f, "A", "haz A", "20:00");
        let b = add(&f, "B", "haz B", "20:00");
        f.service.set_enabled(&b.id, false).unwrap(); // disabled routines can still be run by hand

        let res = f.scheduler.run_now(&a.id).unwrap();
        assert_eq!(res.state, RunNowState::Started);
        f.h.provider.started.notified().await;
        // A is running: it cannot be started again.
        assert!(f
            .scheduler
            .run_now(&a.id)
            .unwrap_err()
            .contains("ya se está ejecutando"));
        // B waits behind it, once.
        assert_eq!(
            f.scheduler.run_now(&b.id).unwrap().state,
            RunNowState::Queued
        );
        assert_eq!(
            f.scheduler.run_now(&b.id).unwrap().state,
            RunNowState::Queued
        );
        assert_eq!(f.scheduler.queued_ids(), vec![b.id.clone()]);
        assert!(f
            .scheduler
            .run_now("00000000-0000-4000-8000-000000000000")
            .unwrap_err()
            .contains("no existe"));

        f.h.runner.stop();
        wait_for(&f, &a.id, "detenida").await;
        f.scheduler.tick();
        wait_for(&f, &b.id, "completada").await;
    }
}
