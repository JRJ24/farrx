use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use rusqlite::Connection;

use super::StorageError;

/// Shared handle to the single SQLite connection (WAL, foreign keys on).
#[derive(Clone)]
pub struct Db(Arc<Mutex<Connection>>);

impl Db {
    pub(crate) fn conn(&self) -> MutexGuard<'_, Connection> {
        // A poisoned lock only means another thread panicked; the data is still consistent.
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

const MIGRATIONS: &[&str] = &[
    // 1: base schema
    "
  CREATE TABLE settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
  );
  CREATE TABLE conversations (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
  );
  CREATE TABLE messages (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    role TEXT NOT NULL CHECK (role IN ('user', 'assistant')),
    content_json TEXT NOT NULL,
    display_text TEXT NOT NULL,
    created_at TEXT NOT NULL
  );
  CREATE INDEX idx_messages_conversation ON messages(conversation_id, id);
  CREATE TABLE audit_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ts TEXT NOT NULL,
    task_id TEXT,
    kind TEXT NOT NULL,
    tool TEXT,
    action TEXT NOT NULL,
    target TEXT,
    decision TEXT NOT NULL,
    outcome TEXT,
    detail TEXT
  );
  CREATE TRIGGER audit_log_no_update BEFORE UPDATE ON audit_log
    BEGIN SELECT RAISE(ABORT, 'audit_log is append-only'); END;
  CREATE TRIGGER audit_log_no_delete BEFORE DELETE ON audit_log
    BEGIN SELECT RAISE(ABORT, 'audit_log is append-only'); END;
  CREATE TABLE egress_log (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    ts TEXT NOT NULL,
    task_id TEXT,
    provider TEXT NOT NULL,
    model TEXT NOT NULL,
    text_bytes INTEGER NOT NULL,
    image_count INTEGER NOT NULL,
    summary TEXT NOT NULL
  );
  ",
    // 2: connectors (S20) and the level the user chose per tool (S4)
    "
  CREATE TABLE connectors (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    slug TEXT NOT NULL UNIQUE,
    kind TEXT NOT NULL CHECK (kind IN ('stdio', 'http')),
    command TEXT,
    args_json TEXT NOT NULL,
    env_json TEXT NOT NULL,
    url TEXT,
    enabled INTEGER NOT NULL,
    created_at TEXT NOT NULL
  );
  CREATE TABLE connector_tool_levels (
    connector_id TEXT NOT NULL REFERENCES connectors(id) ON DELETE CASCADE,
    tool TEXT NOT NULL,
    level TEXT NOT NULL CHECK (level IN ('read', 'modify', 'dangerous', 'blocked')),
    PRIMARY KEY (connector_id, tool)
  );
  ",
    // 3: routines with their run history (S23) and user-visible memories (S24)
    "
  CREATE TABLE routines (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    instruction TEXT NOT NULL,
    schedule_json TEXT NOT NULL,
    enabled INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    last_run_at TEXT,
    last_status TEXT,
    next_run_at TEXT,
    conversation_id TEXT
  );
  CREATE INDEX idx_routines_next ON routines(enabled, next_run_at);
  CREATE TABLE routine_runs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    routine_id TEXT NOT NULL REFERENCES routines(id) ON DELETE CASCADE,
    started_at TEXT NOT NULL,
    finished_at TEXT,
    status TEXT NOT NULL,
    task_id TEXT,
    summary TEXT
  );
  CREATE INDEX idx_routine_runs_routine ON routine_runs(routine_id, id);
  CREATE TABLE memories (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    text TEXT NOT NULL CHECK (length(text) <= 500),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    source TEXT NOT NULL CHECK (source IN ('user', 'agent'))
  );
  ",
    // 4: third-party web accounts (S29) and the last status check of every account
    "
  CREATE TABLE web_accounts (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    name_key TEXT NOT NULL UNIQUE,
    url TEXT NOT NULL,
    host TEXT NOT NULL UNIQUE,
    read_only INTEGER NOT NULL,
    created_at TEXT NOT NULL
  );
  CREATE TABLE web_account_status (
    account_id TEXT PRIMARY KEY,
    status TEXT NOT NULL CHECK (status IN ('connected', 'no_session', 'error')),
    detail TEXT,
    checked_at TEXT NOT NULL
  );
  ",
];

pub fn open_database(file: &Path) -> Result<Db, StorageError> {
    let conn = Connection::open(file)?;
    init(conn)
}

pub fn open_memory() -> Result<Db, StorageError> {
    init(Connection::open_in_memory()?)
}

fn init(mut conn: Connection) -> Result<Db, StorageError> {
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")?;
    migrate(&mut conn)?;
    Ok(Db(Arc::new(Mutex::new(conn))))
}

fn migrate(conn: &mut Connection) -> Result<(), StorageError> {
    let current: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let current = usize::try_from(current).unwrap_or(0);
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.execute_batch(&format!("PRAGMA user_version = {}", i + 1))?;
        tx.commit()?;
    }
    Ok(())
}

pub fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_set_user_version_and_are_idempotent() {
        let dir = std::env::temp_dir().join(format!("farrx-db-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("t.db");
        {
            let db = open_database(&file).unwrap();
            let v: i64 = db
                .conn()
                .query_row("PRAGMA user_version", [], |r| r.get(0))
                .unwrap();
            let v = v as usize;
            assert_eq!(v, MIGRATIONS.len());
        }
        let db = open_database(&file).unwrap();
        let v: i64 = db
            .conn()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        let v = v as usize;
        assert_eq!(v, MIGRATIONS.len());
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_version_2_database_migrates_to_the_current_schema_keeping_its_data() {
        let dir = std::env::temp_dir().join(format!("farrx-db-v2-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("old.db");
        {
            // A database exactly as Phase 3 left it.
            let conn = Connection::open(&file).unwrap();
            conn.execute_batch(MIGRATIONS[0]).unwrap();
            conn.execute_batch(MIGRATIONS[1]).unwrap();
            conn.execute_batch("PRAGMA user_version = 2").unwrap();
            conn.execute(
                "INSERT INTO conversations (id, title, created_at, updated_at) VALUES ('c1', 'vieja', 't', 't')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('settings', '{\"maxSteps\": 12}')",
                [],
            )
            .unwrap();
        }
        let db = open_database(&file).unwrap();
        let version: i64 = db
            .conn()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version as usize, MIGRATIONS.len());
        assert!(MIGRATIONS.len() >= 3);
        for table in [
            "routines",
            "routine_runs",
            "memories",
            "web_accounts",
            "web_account_status",
        ] {
            let n: i64 = db
                .conn()
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
                .unwrap();
            assert_eq!(n, 0, "{table}");
        }
        let title: String = db
            .conn()
            .query_row("SELECT title FROM conversations WHERE id = 'c1'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(title, "vieja");
        assert_eq!(
            crate::storage::SettingsRepo::new(db.clone())
                .get()
                .max_steps,
            12
        );
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
