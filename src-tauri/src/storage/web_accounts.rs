//! Third-party web accounts added by the user (S29) and the last status check of every account
//! (built-in services included). Only the start URL and the check result are stored: never
//! cookies, passwords or page content (S9); the session lives in the Edge profile.

use std::collections::HashMap;

use rusqlite::{params, OptionalExtension, Row};

use super::{Db, StorageError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRow {
    pub id: String,
    pub name: String,
    pub url: String,
    pub host: String,
    pub read_only: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusRow {
    /// `connected`, `no_session` or `error`.
    pub status: String,
    pub detail: Option<String>,
    pub checked_at: String,
}

fn from_row(r: &Row<'_>) -> rusqlite::Result<AccountRow> {
    Ok(AccountRow {
        id: r.get("id")?,
        name: r.get("name")?,
        url: r.get("url")?,
        host: r.get("host")?,
        read_only: r.get::<_, i64>("read_only")? != 0,
        created_at: r.get("created_at")?,
    })
}

#[derive(Clone)]
pub struct WebAccountsRepo {
    db: Db,
}

impl WebAccountsRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub fn list(&self) -> Result<Vec<AccountRow>, StorageError> {
        let conn = self.db.conn();
        let mut stmt = conn.prepare("SELECT * FROM web_accounts ORDER BY rowid")?;
        let rows = stmt.query_map([], from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn get(&self, id: &str) -> Result<Option<AccountRow>, StorageError> {
        Ok(self
            .db
            .conn()
            .query_row(
                "SELECT * FROM web_accounts WHERE id = ?1",
                params![id],
                from_row,
            )
            .optional()?)
    }

    /// `name_key` (lowercase name) and `host` are unique: the caller checks first, this is the backstop.
    pub fn insert(&self, a: &AccountRow) -> Result<(), StorageError> {
        self.db.conn().execute(
            "INSERT INTO web_accounts (id, name, name_key, url, host, read_only, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                a.id,
                a.name,
                a.name.to_lowercase(),
                a.url,
                a.host,
                i64::from(a.read_only),
                a.created_at
            ],
        )?;
        Ok(())
    }

    /// Deletes the account and its status. False when it did not exist.
    pub fn delete(&self, id: &str) -> Result<bool, StorageError> {
        let conn = self.db.conn();
        conn.execute(
            "DELETE FROM web_account_status WHERE account_id = ?1",
            params![id],
        )?;
        Ok(conn.execute("DELETE FROM web_accounts WHERE id = ?1", params![id])? > 0)
    }

    pub fn set_status(
        &self,
        id: &str,
        status: &str,
        detail: Option<&str>,
        checked_at: &str,
    ) -> Result<(), StorageError> {
        self.db.conn().execute(
            "INSERT INTO web_account_status (account_id, status, detail, checked_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(account_id) DO UPDATE SET status = excluded.status, detail = excluded.detail, checked_at = excluded.checked_at",
            params![id, status, detail, checked_at],
        )?;
        Ok(())
    }

    pub fn statuses(&self) -> Result<HashMap<String, StatusRow>, StorageError> {
        let conn = self.db.conn();
        let mut stmt =
            conn.prepare("SELECT account_id, status, detail, checked_at FROM web_account_status")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                StatusRow {
                    status: r.get(1)?,
                    detail: r.get(2)?,
                    checked_at: r.get(3)?,
                },
            ))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::open_memory;

    fn row(id: &str, name: &str, host: &str) -> AccountRow {
        AccountRow {
            id: id.into(),
            name: name.into(),
            url: format!("https://{host}/"),
            host: host.into(),
            read_only: true,
            created_at: "2026-01-01T00:00:00.000Z".into(),
        }
    }

    #[test]
    fn stores_lists_and_deletes_accounts_with_their_status() {
        let repo = WebAccountsRepo::new(open_memory().unwrap());
        repo.insert(&row("a", "Uno", "uno.example.com")).unwrap();
        repo.insert(&row("b", "Dos", "dos.example.com")).unwrap();
        assert_eq!(repo.list().unwrap().len(), 2);
        assert_eq!(repo.get("a").unwrap().unwrap().host, "uno.example.com");
        assert!(repo.get("zz").unwrap().is_none());
        repo.set_status("a", "connected", None, "t1").unwrap();
        repo.set_status("a", "error", Some("x"), "t2").unwrap();
        let s = repo.statuses().unwrap();
        assert_eq!(s["a"].status, "error");
        assert_eq!(s["a"].detail.as_deref(), Some("x"));
        assert_eq!(s["a"].checked_at, "t2");
        assert!(repo.delete("a").unwrap());
        assert!(!repo.delete("a").unwrap());
        assert!(repo.statuses().unwrap().is_empty());
        assert_eq!(repo.list().unwrap().len(), 1);
    }

    #[test]
    fn name_and_host_are_unique_and_status_values_are_checked() {
        let repo = WebAccountsRepo::new(open_memory().unwrap());
        repo.insert(&row("a", "Uno", "uno.example.com")).unwrap();
        assert!(repo.insert(&row("b", "UNO", "otro.example.com")).is_err());
        assert!(repo.insert(&row("c", "Tres", "uno.example.com")).is_err());
        assert!(repo.set_status("a", "raro", None, "t").is_err());
        assert_eq!(repo.list().unwrap().len(), 1);
    }
}
