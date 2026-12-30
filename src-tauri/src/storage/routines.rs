use rusqlite::{params, OptionalExtension};

use super::{Db, StorageError};
use crate::routines::Schedule;
use crate::types::{Routine, RoutineRun};

/// Run history kept per routine.
const KEEP_RUNS: i64 = 100;

/// Routines and their run history (S23). Timestamps are local wall-clock strings
/// (`YYYY-MM-DDTHH:MM:SS`), so comparing them as text orders them in time.
#[derive(Clone)]
pub struct RoutinesRepo {
    db: Db,
}

const COLS: &str = "id, name, instruction, schedule_json, enabled, created_at, updated_at, last_run_at, last_status, next_run_at";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Routine> {
    let json: String = r.get(3)?;
    let schedule: Schedule = serde_json::from_str(&json).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(Routine {
        id: r.get(0)?,
        name: r.get(1)?,
        instruction: r.get(2)?,
        schedule,
        enabled: r.get::<_, i64>(4)? != 0,
        created_at: r.get(5)?,
        updated_at: r.get(6)?,
        last_run_at: r.get(7)?,
        last_status: r.get(8)?,
        next_run_at: r.get(9)?,
    })
}

fn run_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<RoutineRun> {
    Ok(RoutineRun {
        id: r.get(0)?,
        routine_id: r.get(1)?,
        started_at: r.get(2)?,
        finished_at: r.get(3)?,
        status: r.get(4)?,
        task_id: r.get(5)?,
        summary: r.get(6)?,
    })
}

impl RoutinesRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub fn count(&self) -> Result<i64, StorageError> {
        Ok(self
            .db
            .conn()
            .query_row("SELECT COUNT(*) FROM routines", [], |r| r.get(0))?)
    }

    pub fn list(&self) -> Result<Vec<Routine>, StorageError> {
        let conn = self.db.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT {COLS} FROM routines ORDER BY created_at, rowid"
        ))?;
        let rows = stmt.query_map([], row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn get(&self, id: &str) -> Result<Option<Routine>, StorageError> {
        Ok(self
            .db
            .conn()
            .query_row(
                &format!("SELECT {COLS} FROM routines WHERE id = ?1"),
                params![id],
                row,
            )
            .optional()?)
    }

    pub fn insert(&self, r: &Routine) -> Result<(), StorageError> {
        let json =
            serde_json::to_string(&r.schedule).map_err(|e| StorageError::Invalid(e.to_string()))?;
        self.db.conn().execute(
            "INSERT INTO routines (id, name, instruction, schedule_json, enabled, created_at, updated_at, last_run_at, last_status, next_run_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                r.id,
                r.name,
                r.instruction,
                json,
                i64::from(r.enabled),
                r.created_at,
                r.updated_at,
                r.last_run_at,
                r.last_status,
                r.next_run_at
            ],
        )?;
        Ok(())
    }

    /// Replaces the user-editable fields and the computed next run.
    pub fn update(&self, r: &Routine) -> Result<bool, StorageError> {
        let json =
            serde_json::to_string(&r.schedule).map_err(|e| StorageError::Invalid(e.to_string()))?;
        Ok(self.db.conn().execute(
            "UPDATE routines SET name = ?2, instruction = ?3, schedule_json = ?4, enabled = ?5, updated_at = ?6, next_run_at = ?7 WHERE id = ?1",
            params![
                r.id,
                r.name,
                r.instruction,
                json,
                i64::from(r.enabled),
                r.updated_at,
                r.next_run_at
            ],
        )? > 0)
    }

    pub fn delete(&self, id: &str) -> Result<bool, StorageError> {
        Ok(self
            .db
            .conn()
            .execute("DELETE FROM routines WHERE id = ?1", params![id])?
            > 0)
    }

    pub fn set_enabled(
        &self,
        id: &str,
        enabled: bool,
        next_run_at: Option<&str>,
        updated_at: &str,
    ) -> Result<bool, StorageError> {
        Ok(self.db.conn().execute(
            "UPDATE routines SET enabled = ?2, next_run_at = ?3, updated_at = ?4 WHERE id = ?1",
            params![id, i64::from(enabled), next_run_at, updated_at],
        )? > 0)
    }

    pub fn set_next_run(&self, id: &str, next_run_at: Option<&str>) -> Result<(), StorageError> {
        self.db.conn().execute(
            "UPDATE routines SET next_run_at = ?2 WHERE id = ?1",
            params![id, next_run_at],
        )?;
        Ok(())
    }

    /// Records the outcome shown in the routines list.
    pub fn set_last(
        &self,
        id: &str,
        last_run_at: Option<&str>,
        status: &str,
    ) -> Result<(), StorageError> {
        self.db.conn().execute(
            "UPDATE routines SET last_run_at = COALESCE(?2, last_run_at), last_status = ?3 WHERE id = ?1",
            params![id, last_run_at, status],
        )?;
        Ok(())
    }

    pub fn conversation_id(&self, id: &str) -> Result<Option<String>, StorageError> {
        let found: Option<Option<String>> = self
            .db
            .conn()
            .query_row(
                "SELECT conversation_id FROM routines WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.flatten())
    }

    pub fn set_conversation(&self, id: &str, conversation_id: &str) -> Result<(), StorageError> {
        self.db.conn().execute(
            "UPDATE routines SET conversation_id = ?2 WHERE id = ?1",
            params![id, conversation_id],
        )?;
        Ok(())
    }

    /// Enabled routines whose next run is at or before `now`, oldest first.
    pub fn due(&self, now: &str) -> Result<Vec<Routine>, StorageError> {
        let conn = self.db.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT {COLS} FROM routines WHERE enabled = 1 AND next_run_at IS NOT NULL AND next_run_at <= ?1 ORDER BY next_run_at, rowid"
        ))?;
        let rows = stmt.query_map(params![now], row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn add_run(
        &self,
        routine_id: &str,
        started_at: &str,
        finished_at: Option<&str>,
        status: &str,
        task_id: Option<&str>,
        summary: Option<&str>,
    ) -> Result<i64, StorageError> {
        let conn = self.db.conn();
        conn.execute(
            "INSERT INTO routine_runs (routine_id, started_at, finished_at, status, task_id, summary) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![routine_id, started_at, finished_at, status, task_id, summary],
        )?;
        let id = conn.last_insert_rowid();
        conn.execute(
            "DELETE FROM routine_runs WHERE routine_id = ?1 AND id NOT IN (SELECT id FROM routine_runs WHERE routine_id = ?1 ORDER BY id DESC LIMIT ?2)",
            params![routine_id, KEEP_RUNS],
        )?;
        Ok(id)
    }

    pub fn finish_run(
        &self,
        run_id: i64,
        finished_at: &str,
        status: &str,
        summary: Option<&str>,
    ) -> Result<(), StorageError> {
        self.db.conn().execute(
            "UPDATE routine_runs SET finished_at = ?2, status = ?3, summary = ?4 WHERE id = ?1",
            params![run_id, finished_at, status, summary],
        )?;
        Ok(())
    }

    /// Newest first.
    pub fn runs(&self, routine_id: &str, limit: i64) -> Result<Vec<RoutineRun>, StorageError> {
        let conn = self.db.conn();
        let mut stmt = conn.prepare(
            "SELECT id, routine_id, started_at, finished_at, status, task_id, summary FROM routine_runs WHERE routine_id = ?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![routine_id, limit], run_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::open_memory;

    fn routine(id: &str, next: Option<&str>) -> Routine {
        Routine {
            id: id.into(),
            name: format!("Rutina {id}"),
            instruction: "haz algo".into(),
            schedule: Schedule::Daily {
                time: "09:00".into(),
            },
            enabled: true,
            created_at: "2025-06-01T08:00:00".into(),
            updated_at: "2025-06-01T08:00:00".into(),
            last_run_at: None,
            last_status: None,
            next_run_at: next.map(str::to_string),
        }
    }

    #[test]
    fn routines_round_trip_with_their_schedule() {
        let repo = RoutinesRepo::new(open_memory().unwrap());
        let mut r = routine("a", Some("2025-06-02T09:00:00"));
        r.schedule = Schedule::Weekly {
            days: vec![1, 3],
            time: "09:00".into(),
        };
        repo.insert(&r).unwrap();
        assert_eq!(repo.get("a").unwrap().unwrap(), r);
        assert_eq!(repo.list().unwrap(), [r.clone()]);
        r.name = "Otro".into();
        r.enabled = false;
        r.next_run_at = None;
        assert!(repo.update(&r).unwrap());
        assert_eq!(repo.get("a").unwrap().unwrap(), r);
        assert!(repo.get("zzz").unwrap().is_none());
        assert!(repo.delete("a").unwrap());
        assert!(!repo.delete("a").unwrap());
        assert_eq!(repo.count().unwrap(), 0);
    }

    #[test]
    fn due_returns_only_enabled_routines_at_or_before_now() {
        let repo = RoutinesRepo::new(open_memory().unwrap());
        repo.insert(&routine("late", Some("2025-06-02T09:00:00")))
            .unwrap();
        repo.insert(&routine("future", Some("2025-06-02T09:00:01")))
            .unwrap();
        repo.insert(&routine("none", None)).unwrap();
        let mut off = routine("off", Some("2025-06-02T08:00:00"));
        off.enabled = false;
        repo.insert(&off).unwrap();
        let ids: Vec<_> = repo
            .due("2025-06-02T09:00:00")
            .unwrap()
            .into_iter()
            .map(|r| r.id)
            .collect();
        assert_eq!(ids, ["late"]);
    }

    #[test]
    fn runs_are_listed_newest_first_finished_and_pruned_with_the_routine() {
        let repo = RoutinesRepo::new(open_memory().unwrap());
        repo.insert(&routine("a", None)).unwrap();
        let first = repo
            .add_run(
                "a",
                "2025-06-02T09:00:00",
                None,
                "en_curso",
                Some("t1"),
                None,
            )
            .unwrap();
        repo.finish_run(first, "2025-06-02T09:01:00", "completada", Some("ok"))
            .unwrap();
        repo.add_run(
            "a",
            "2025-06-03T09:00:00",
            Some("2025-06-03T09:00:00"),
            "perdida",
            None,
            None,
        )
        .unwrap();
        let runs = repo.runs("a", 10).unwrap();
        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].status, "perdida");
        assert_eq!(runs[1].status, "completada");
        assert_eq!(runs[1].finished_at.as_deref(), Some("2025-06-02T09:01:00"));
        assert_eq!(runs[1].summary.as_deref(), Some("ok"));
        assert_eq!(runs[1].task_id.as_deref(), Some("t1"));
        assert_eq!(repo.runs("a", 1).unwrap().len(), 1);
        repo.delete("a").unwrap();
        assert!(
            repo.runs("a", 10).unwrap().is_empty(),
            "history goes with the routine"
        );
    }

    #[test]
    fn history_keeps_only_the_latest_runs() {
        let repo = RoutinesRepo::new(open_memory().unwrap());
        repo.insert(&routine("a", None)).unwrap();
        for i in 0..(KEEP_RUNS + 5) {
            repo.add_run(
                "a",
                &format!("2025-06-02T09:{:02}:00", i % 60),
                None,
                "completada",
                None,
                None,
            )
            .unwrap();
        }
        assert_eq!(repo.runs("a", 500).unwrap().len() as i64, KEEP_RUNS);
    }

    #[test]
    fn last_status_and_conversation_are_stored() {
        let repo = RoutinesRepo::new(open_memory().unwrap());
        repo.insert(&routine("a", None)).unwrap();
        assert_eq!(repo.conversation_id("a").unwrap(), None);
        repo.set_conversation("a", "conv-1").unwrap();
        assert_eq!(
            repo.conversation_id("a").unwrap().as_deref(),
            Some("conv-1")
        );
        repo.set_last("a", Some("2025-06-02T09:00:00"), "completada")
            .unwrap();
        repo.set_last("a", None, "fallida").unwrap();
        let r = repo.get("a").unwrap().unwrap();
        assert_eq!(r.last_run_at.as_deref(), Some("2025-06-02T09:00:00"));
        assert_eq!(r.last_status.as_deref(), Some("fallida"));
    }
}
