use rusqlite::params;

use super::{now_iso, Db, StorageError};
use crate::types::{AuditDecision, AuditEntry, EgressEntry, NewEgress};

#[derive(Debug, Clone, Default)]
pub struct AuditInput {
    pub task_id: Option<String>,
    pub kind: String,
    pub tool: Option<String>,
    pub action: String,
    pub target: Option<String>,
    pub decision: Option<AuditDecision>,
    pub outcome: Option<String>,
    pub detail: Option<String>,
}

const MAX_FIELD: usize = 4000;

fn clip(v: &str) -> String {
    if v.chars().count() > MAX_FIELD {
        let cut: String = v.chars().take(MAX_FIELD).collect();
        format!("{cut}…")
    } else {
        v.to_string()
    }
}

/// Append-only action log (S13). The table rejects UPDATE/DELETE via triggers.
#[derive(Clone)]
pub struct AuditRepo {
    db: Db,
}

impl AuditRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    /// Test hook: make every tool audit insert fail, to prove nothing runs unlogged.
    #[cfg(test)]
    pub fn fail_tool_inserts_for_test(&self) {
        self.db
            .conn()
            .execute_batch(
                "CREATE TRIGGER audit_fail BEFORE INSERT ON audit_log WHEN NEW.kind = 'tool' \
                 BEGIN SELECT RAISE(ABORT, 'audit unavailable'); END;",
            )
            .expect("create failing trigger");
    }

    pub fn append(&self, e: AuditInput) -> Result<(), StorageError> {
        self.db.conn().execute(
            "INSERT INTO audit_log (ts, task_id, kind, tool, action, target, decision, outcome, detail) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                now_iso(),
                e.task_id,
                e.kind,
                e.tool,
                clip(&e.action),
                e.target.as_deref().map(clip),
                e.decision.unwrap_or(AuditDecision::NotApplicable).as_str(),
                e.outcome.as_deref().map(clip),
                e.detail.as_deref().map(clip),
            ],
        )?;
        Ok(())
    }

    pub fn list(&self, limit: i64, offset: i64) -> Result<Vec<AuditEntry>, StorageError> {
        let conn = self.db.conn();
        let mut stmt = conn.prepare("SELECT id, ts, task_id, kind, tool, action, target, decision, outcome, detail FROM audit_log ORDER BY id DESC LIMIT ?1 OFFSET ?2")?;
        let rows = stmt.query_map(params![limit, offset], |r| {
            Ok(AuditEntry {
                id: r.get(0)?,
                ts: r.get(1)?,
                task_id: r.get(2)?,
                kind: r.get(3)?,
                tool: r.get(4)?,
                action: r.get(5)?,
                target: r.get(6)?,
                decision: AuditDecision::parse(&r.get::<_, String>(7)?),
                outcome: r.get(8)?,
                detail: r.get(9)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn append_egress(&self, e: &NewEgress) -> Result<(), StorageError> {
        self.db.conn().execute(
            "INSERT INTO egress_log (ts, task_id, provider, model, text_bytes, image_count, summary) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![e.ts, e.task_id, e.provider, e.model, e.text_bytes, e.image_count, e.summary],
        )?;
        Ok(())
    }

    pub fn list_egress(&self, limit: i64, offset: i64) -> Result<Vec<EgressEntry>, StorageError> {
        let conn = self.db.conn();
        let mut stmt = conn.prepare("SELECT id, ts, task_id, provider, model, text_bytes, image_count, summary FROM egress_log ORDER BY id DESC LIMIT ?1 OFFSET ?2")?;
        let rows = stmt.query_map(params![limit, offset], |r| {
            Ok(EgressEntry {
                id: r.get(0)?,
                ts: r.get(1)?,
                task_id: r.get(2)?,
                provider: r.get(3)?,
                model: r.get(4)?,
                text_bytes: r.get(5)?,
                image_count: r.get(6)?,
                summary: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::open_memory;

    fn input(action: &str, tool: &str, decision: AuditDecision) -> AuditInput {
        AuditInput {
            task_id: Some("t".into()),
            kind: "tool".into(),
            tool: Some(tool.into()),
            action: action.into(),
            decision: Some(decision),
            ..Default::default()
        }
    }

    #[test]
    fn appends_entries_and_lists_newest_first() {
        let audit = AuditRepo::new(open_memory().unwrap());
        audit
            .append(input("primero", "a", AuditDecision::Allowed))
            .unwrap();
        audit
            .append(input("segundo", "b", AuditDecision::Denied))
            .unwrap();
        let rows = audit.list(10, 0).unwrap();
        let actions: Vec<_> = rows.iter().map(|r| r.action.as_str()).collect();
        assert_eq!(actions, ["segundo", "primero"]);
        assert_eq!(rows[0].decision, AuditDecision::Denied);
    }

    #[test]
    fn is_append_only_at_the_database_level() {
        let db = open_memory().unwrap();
        let audit = AuditRepo::new(db.clone());
        audit
            .append(AuditInput {
                kind: "tool".into(),
                action: "x".into(),
                decision: Some(AuditDecision::Allowed),
                ..Default::default()
            })
            .unwrap();
        let upd = db
            .conn()
            .execute("UPDATE audit_log SET action = 'falso'", [])
            .unwrap_err();
        assert!(upd.to_string().contains("append-only"), "{upd}");
        let del = db.conn().execute("DELETE FROM audit_log", []).unwrap_err();
        assert!(del.to_string().contains("append-only"), "{del}");
        assert_eq!(audit.list(10, 0).unwrap().len(), 1);
    }

    #[test]
    fn egress_entries_round_trip_newest_first() {
        let audit = AuditRepo::new(open_memory().unwrap());
        for n in 0..2 {
            audit
                .append_egress(&NewEgress {
                    ts: now_iso(),
                    task_id: Some("t".into()),
                    provider: "anthropic".into(),
                    model: "m".into(),
                    text_bytes: 10 + n,
                    image_count: 0,
                    summary: format!("s{n}"),
                })
                .unwrap();
        }
        let rows = audit.list_egress(10, 0).unwrap();
        assert_eq!(rows[0].summary, "s1");
        assert_eq!(rows[1].text_bytes, 10);
    }

    #[test]
    fn clips_very_long_fields() {
        let audit = AuditRepo::new(open_memory().unwrap());
        audit
            .append(AuditInput {
                kind: "k".into(),
                action: "a".repeat(5000),
                ..Default::default()
            })
            .unwrap();
        let row = &audit.list(1, 0).unwrap()[0];
        assert_eq!(row.action.chars().count(), MAX_FIELD + 1);
        assert!(row.action.ends_with('…'));
    }
}
