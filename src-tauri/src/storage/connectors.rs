//! Connector configuration and the level the user chose per tool (S4, S20).
//! Credentials are NOT stored here: they live in the OS-encrypted store.

use rusqlite::{params, OptionalExtension, Row};

use super::{now_iso, Db, StorageError};
use crate::connectors::{Connector, ConnectorKind, EnvVar};
use crate::types::RiskLevel;

#[derive(Clone)]
pub struct ConnectorStore {
    db: Db,
}

fn level_str(l: RiskLevel) -> &'static str {
    match l {
        RiskLevel::Read => "read",
        RiskLevel::Modify => "modify",
        RiskLevel::Dangerous => "dangerous",
        RiskLevel::Blocked => "blocked",
    }
}

fn parse_level(s: &str) -> RiskLevel {
    match s {
        "read" => RiskLevel::Read,
        "modify" => RiskLevel::Modify,
        "blocked" => RiskLevel::Blocked,
        // Anything unknown is treated as the safe default: ask every time.
        _ => RiskLevel::Dangerous,
    }
}

fn from_row(r: &Row<'_>) -> rusqlite::Result<Connector> {
    let kind: String = r.get("kind")?;
    let args: String = r.get("args_json")?;
    let env: String = r.get("env_json")?;
    let bad = |e: serde_json::Error| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    };
    Ok(Connector {
        id: r.get("id")?,
        name: r.get("name")?,
        slug: r.get("slug")?,
        kind: if kind == "http" {
            ConnectorKind::Http
        } else {
            ConnectorKind::Stdio
        },
        command: r.get("command")?,
        args: serde_json::from_str::<Vec<String>>(&args).map_err(bad)?,
        env: serde_json::from_str::<Vec<EnvVar>>(&env).map_err(bad)?,
        url: r.get("url")?,
        enabled: r.get::<_, i64>("enabled")? != 0,
    })
}

impl ConnectorStore {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub fn list(&self) -> Result<Vec<Connector>, StorageError> {
        let conn = self.db.conn();
        let mut stmt = conn.prepare("SELECT * FROM connectors ORDER BY created_at, rowid")?;
        let rows = stmt.query_map([], from_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn get(&self, id: &str) -> Result<Option<Connector>, StorageError> {
        Ok(self
            .db
            .conn()
            .query_row(
                "SELECT * FROM connectors WHERE id = ?1",
                params![id],
                from_row,
            )
            .optional()?)
    }

    pub fn slug_owner(&self, slug: &str) -> Result<Option<String>, StorageError> {
        Ok(self
            .db
            .conn()
            .query_row(
                "SELECT id FROM connectors WHERE slug = ?1",
                params![slug],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn count(&self) -> Result<usize, StorageError> {
        let n: i64 = self
            .db
            .conn()
            .query_row("SELECT COUNT(*) FROM connectors", [], |r| r.get(0))?;
        Ok(usize::try_from(n).unwrap_or(0))
    }

    /// Inserts or updates (keeps `created_at` and the tool levels of an existing one).
    pub fn upsert(&self, c: &Connector) -> Result<(), StorageError> {
        let args =
            serde_json::to_string(&c.args).map_err(|e| StorageError::Invalid(e.to_string()))?;
        let env =
            serde_json::to_string(&c.env).map_err(|e| StorageError::Invalid(e.to_string()))?;
        self.db.conn().execute(
            "INSERT INTO connectors (id, name, slug, kind, command, args_json, env_json, url, enabled, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, slug = excluded.slug,
               kind = excluded.kind, command = excluded.command, args_json = excluded.args_json,
               env_json = excluded.env_json, url = excluded.url, enabled = excluded.enabled",
            params![
                c.id,
                c.name,
                c.slug,
                c.kind.as_str(),
                c.command,
                args,
                env,
                c.url,
                i64::from(c.enabled),
                now_iso()
            ],
        )?;
        Ok(())
    }

    pub fn delete(&self, id: &str) -> Result<(), StorageError> {
        self.db
            .conn()
            .execute("DELETE FROM connectors WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// The user's level for a tool; `dangerous` until the user picks another.
    pub fn level(&self, id: &str, tool: &str) -> RiskLevel {
        self.db
            .conn()
            .query_row(
                "SELECT level FROM connector_tool_levels WHERE connector_id = ?1 AND tool = ?2",
                params![id, tool],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
            .map_or(RiskLevel::Dangerous, |s| parse_level(&s))
    }

    pub fn set_level(&self, id: &str, tool: &str, level: RiskLevel) -> Result<(), StorageError> {
        self.db.conn().execute(
            "INSERT INTO connector_tool_levels (connector_id, tool, level) VALUES (?1, ?2, ?3)
             ON CONFLICT(connector_id, tool) DO UPDATE SET level = excluded.level",
            params![id, tool, level_str(level)],
        )?;
        Ok(())
    }

    /// Forgets the levels of a connector whose launch target changed (a different program
    /// or service may expose different tools): they start again at `dangerous`.
    pub fn clear_levels(&self, id: &str) -> Result<(), StorageError> {
        self.db.conn().execute(
            "DELETE FROM connector_tool_levels WHERE connector_id = ?1",
            params![id],
        )?;
        Ok(())
    }
}
