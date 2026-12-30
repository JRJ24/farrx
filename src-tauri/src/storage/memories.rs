use rusqlite::{params, OptionalExtension};

use super::{now_iso, Db, StorageError};
use crate::memory::{validate_text, MAX_MEMORIES};
use crate::types::{MemoryItem, MemorySource};

/// User-visible preferences (S24). Every write goes through `memory::validate_text`,
/// so neither the UI nor the agent can store confidential data (S9).
#[derive(Clone)]
pub struct MemoryRepo {
    db: Db,
}

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<MemoryItem> {
    let source: String = r.get(2)?;
    Ok(MemoryItem {
        id: r.get(0)?,
        text: r.get(1)?,
        source: if source == "agent" {
            MemorySource::Agent
        } else {
            MemorySource::User
        },
        created_at: r.get(3)?,
        updated_at: r.get(4)?,
    })
}

const COLS: &str = "id, text, source, created_at, updated_at";

impl MemoryRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    /// Newest first.
    pub fn list(&self) -> Result<Vec<MemoryItem>, StorageError> {
        let conn = self.db.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT {COLS} FROM memories ORDER BY updated_at DESC, id DESC"
        ))?;
        let rows = stmt.query_map([], row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn get(&self, id: i64) -> Result<Option<MemoryItem>, StorageError> {
        Ok(self
            .db
            .conn()
            .query_row(
                &format!("SELECT {COLS} FROM memories WHERE id = ?1"),
                params![id],
                row,
            )
            .optional()?)
    }

    /// Adds a memory. The same text again only refreshes the existing one.
    pub fn add(&self, text: &str, source: MemorySource) -> Result<MemoryItem, StorageError> {
        let text = validate_text(text).map_err(StorageError::Invalid)?;
        let ts = now_iso();
        let id = {
            let conn = self.db.conn();
            let existing: Option<i64> = conn
                .query_row(
                    "SELECT id FROM memories WHERE text = ?1",
                    params![text],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(id) = existing {
                conn.execute(
                    "UPDATE memories SET updated_at = ?1 WHERE id = ?2",
                    params![ts, id],
                )?;
                id
            } else {
                let count: i64 =
                    conn.query_row("SELECT COUNT(*) FROM memories", [], |r| r.get(0))?;
                if count >= MAX_MEMORIES as i64 {
                    return Err(StorageError::Invalid(format!(
                        "Ya hay {MAX_MEMORIES} memorias guardadas. Borra alguna antes de añadir otra."
                    )));
                }
                conn.execute(
                    "INSERT INTO memories (text, created_at, updated_at, source) VALUES (?1, ?2, ?2, ?3)",
                    params![text, ts, source.as_str()],
                )?;
                conn.last_insert_rowid()
            }
        };
        self.get(id)?
            .ok_or_else(|| StorageError::Invalid("No se pudo guardar la memoria.".into()))
    }

    /// Edits a memory; an invalid text changes nothing.
    pub fn update(&self, id: i64, text: &str) -> Result<MemoryItem, StorageError> {
        let text = validate_text(text).map_err(StorageError::Invalid)?;
        let changed = {
            let conn = self.db.conn();
            let clash: Option<i64> = conn
                .query_row(
                    "SELECT id FROM memories WHERE text = ?1 AND id <> ?2",
                    params![text, id],
                    |r| r.get(0),
                )
                .optional()?;
            if clash.is_some() {
                return Err(StorageError::Invalid(
                    "Ya existe una memoria con ese texto.".into(),
                ));
            }
            // An edit by the user makes it the user's memory.
            conn.execute(
                "UPDATE memories SET text = ?1, updated_at = ?2, source = 'user' WHERE id = ?3",
                params![text, now_iso(), id],
            )?
        };
        if changed == 0 {
            return Err(StorageError::Invalid("Esa memoria no existe.".into()));
        }
        self.get(id)?
            .ok_or_else(|| StorageError::Invalid("Esa memoria no existe.".into()))
    }

    /// True when something was deleted.
    pub fn delete(&self, id: i64) -> Result<bool, StorageError> {
        Ok(self
            .db
            .conn()
            .execute("DELETE FROM memories WHERE id = ?1", params![id])?
            > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::open_memory;

    fn repo() -> MemoryRepo {
        MemoryRepo::new(open_memory().unwrap())
    }

    #[test]
    fn add_list_edit_delete_round_trip() {
        let r = repo();
        let a = r.add("  Respuestas breves ", MemorySource::User).unwrap();
        assert_eq!(a.text, "Respuestas breves");
        assert_eq!(a.source, MemorySource::User);
        let b = r.add("Tutéame", MemorySource::Agent).unwrap();
        assert_eq!(b.source, MemorySource::Agent);
        let ids: Vec<_> = r.list().unwrap().into_iter().map(|m| m.id).collect();
        assert_eq!(ids, [b.id, a.id], "newest first");

        let edited = r.update(b.id, "Háblame de tú").unwrap();
        assert_eq!(edited.text, "Háblame de tú");
        assert_eq!(edited.source, MemorySource::User);
        assert_eq!(edited.created_at, b.created_at);

        assert!(r.delete(a.id).unwrap());
        assert!(!r.delete(a.id).unwrap());
        assert_eq!(r.list().unwrap().len(), 1);
    }

    #[test]
    fn invalid_writes_change_nothing() {
        let r = repo();
        let a = r.add("Respuestas breves", MemorySource::User).unwrap();
        for bad in ["", "   ", "mi contraseña es 1234", &"x ".repeat(300)] {
            assert!(r.add(bad, MemorySource::User).is_err(), "{bad}");
            assert!(r.update(a.id, bad).is_err(), "{bad}");
        }
        assert!(r.update(9999, "Otra").is_err());
        let all = r.list().unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].text, "Respuestas breves");
        assert_eq!(all[0].updated_at, a.updated_at);
    }

    #[test]
    fn duplicate_text_is_not_stored_twice() {
        let r = repo();
        let a = r.add("Respuestas breves", MemorySource::User).unwrap();
        let again = r.add("Respuestas breves", MemorySource::Agent).unwrap();
        assert_eq!(again.id, a.id);
        assert_eq!(
            again.source,
            MemorySource::User,
            "source of the first save is kept"
        );
        assert_eq!(r.list().unwrap().len(), 1);
        let other = r.add("Tutéame", MemorySource::User).unwrap();
        assert!(r.update(other.id, "Respuestas breves").is_err());
    }

    #[test]
    fn the_number_of_memories_is_capped() {
        let r = repo();
        for i in 0..MAX_MEMORIES {
            r.add(&format!("Preferencia número {i}"), MemorySource::User)
                .unwrap();
        }
        let e = r
            .add("Una más", MemorySource::User)
            .unwrap_err()
            .to_string();
        assert!(e.contains("200"), "{e}");
        assert_eq!(r.list().unwrap().len(), MAX_MEMORIES);
    }
}
