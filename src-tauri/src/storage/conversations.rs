use rusqlite::{params, OptionalExtension};

use super::{now_iso, Db, StorageError};
use crate::llm::types::{LlmContentBlock, LlmMessage, LlmRole};
use crate::types::{ChatMessageView, ChatRole, ConversationSummary};

/// Chat history (S2). Stores the full provider-neutral message plus a display text.
#[derive(Clone)]
pub struct ConversationsRepo {
    db: Db,
}

impl ConversationsRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub fn create(&self, title: &str) -> Result<String, StorageError> {
        let id = uuid::Uuid::new_v4().to_string();
        let ts = now_iso();
        let title: String = title.chars().take(120).collect();
        self.db.conn().execute(
            "INSERT INTO conversations (id, title, created_at, updated_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, title, ts, ts],
        )?;
        Ok(id)
    }

    pub fn exists(&self, id: &str) -> Result<bool, StorageError> {
        let found: Option<i64> = self
            .db
            .conn()
            .query_row(
                "SELECT 1 FROM conversations WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    pub fn list(&self) -> Result<Vec<ConversationSummary>, StorageError> {
        let conn = self.db.conn();
        let mut stmt = conn.prepare("SELECT id, title, created_at, updated_at FROM conversations ORDER BY updated_at DESC LIMIT 200")?;
        let rows = stmt.query_map([], |r| {
            Ok(ConversationSummary {
                id: r.get(0)?,
                title: r.get(1)?,
                created_at: r.get(2)?,
                updated_at: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn delete(&self, id: &str) -> Result<(), StorageError> {
        self.db
            .conn()
            .execute("DELETE FROM conversations WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn append(
        &self,
        conversation_id: &str,
        message: &LlmMessage,
        display_text: &str,
    ) -> Result<(), StorageError> {
        let ts = now_iso();
        let content = serde_json::to_string(&message.content)
            .map_err(|e| StorageError::Invalid(e.to_string()))?;
        let conn = self.db.conn();
        conn.execute(
            "INSERT INTO messages (conversation_id, role, content_json, display_text, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![conversation_id, message.role.as_str(), content, display_text, ts],
        )?;
        conn.execute(
            "UPDATE conversations SET updated_at = ?1 WHERE id = ?2",
            params![ts, conversation_id],
        )?;
        Ok(())
    }

    /// Messages the user sees: user prompts and assistant texts that have display text.
    pub fn list_view(&self, conversation_id: &str) -> Result<Vec<ChatMessageView>, StorageError> {
        let conn = self.db.conn();
        let mut stmt = conn.prepare(
            "SELECT id, role, display_text, created_at FROM messages WHERE conversation_id = ?1 AND display_text <> '' ORDER BY id",
        )?;
        let rows = stmt.query_map(params![conversation_id], |r| {
            let role: String = r.get(1)?;
            Ok(ChatMessageView {
                id: r.get(0)?,
                role: if role == "user" {
                    ChatRole::User
                } else {
                    ChatRole::Assistant
                },
                text: r.get(2)?,
                created_at: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Full history for the model, oldest first, limited to the last `max` messages.
    pub fn history(
        &self,
        conversation_id: &str,
        max: usize,
    ) -> Result<Vec<LlmMessage>, StorageError> {
        let rows: Vec<(String, String)> = {
            let conn = self.db.conn();
            let mut stmt = conn.prepare("SELECT role, content_json FROM messages WHERE conversation_id = ?1 ORDER BY id DESC LIMIT ?2")?;
            let mapped = stmt.query_map(params![conversation_id, max as i64], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?;
            mapped.collect::<Result<_, _>>()?
        };
        let mut messages: Vec<LlmMessage> = Vec::with_capacity(rows.len());
        for (role, json) in rows.into_iter().rev() {
            let content: Vec<LlmContentBlock> = serde_json::from_str(&json)
                .map_err(|e| StorageError::Invalid(format!("Historial dañado: {e}")))?;
            let role = if role == "user" {
                LlmRole::User
            } else {
                LlmRole::Assistant
            };
            messages.push(LlmMessage { role, content });
        }
        // The history must start with a plain user message (no orphan tool_result).
        let start = messages
            .iter()
            .position(|m| {
                m.role == LlmRole::User
                    && m.content
                        .iter()
                        .all(|b| !matches!(b, LlmContentBlock::ToolResult { .. }))
            })
            .unwrap_or(messages.len());
        messages.drain(..start);
        Ok(messages)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::open_memory;
    use serde_json::json;

    fn text(role: LlmRole, t: &str) -> LlmMessage {
        LlmMessage {
            role,
            content: vec![LlmContentBlock::Text { text: t.into() }],
        }
    }

    #[test]
    fn stores_messages_and_returns_visible_history_in_order() {
        let repo = ConversationsRepo::new(open_memory().unwrap());
        let id = repo.create("Hola").unwrap();
        repo.append(&id, &text(LlmRole::User, "hola"), "hola")
            .unwrap();
        repo.append(&id, &text(LlmRole::Assistant, "¡Hola!"), "¡Hola!")
            .unwrap();
        let view: Vec<_> = repo
            .list_view(&id)
            .unwrap()
            .into_iter()
            .map(|m| m.text)
            .collect();
        assert_eq!(view, ["hola", "¡Hola!"]);
        assert_eq!(repo.history(&id, 60).unwrap().len(), 2);
    }

    #[test]
    fn never_starts_model_history_with_an_orphan_tool_result() {
        let repo = ConversationsRepo::new(open_memory().unwrap());
        let id = repo.create("x").unwrap();
        repo.append(&id, &text(LlmRole::User, "a"), "a").unwrap();
        repo.append(
            &id,
            &LlmMessage {
                role: LlmRole::Assistant,
                content: vec![LlmContentBlock::ToolUse {
                    id: "tu1".into(),
                    name: "plan_set".into(),
                    input: json!({}),
                }],
            },
            "",
        )
        .unwrap();
        repo.append(
            &id,
            &LlmMessage {
                role: LlmRole::User,
                content: vec![LlmContentBlock::ToolResult {
                    tool_use_id: "tu1".into(),
                    content: "ok".into(),
                    is_error: false,
                }],
            },
            "",
        )
        .unwrap();
        repo.append(&id, &text(LlmRole::Assistant, "listo"), "listo")
            .unwrap();
        assert!(repo.history(&id, 2).unwrap().is_empty());
    }

    #[test]
    fn deletes_conversations_with_their_messages() {
        let repo = ConversationsRepo::new(open_memory().unwrap());
        let id = repo.create("x").unwrap();
        repo.append(&id, &text(LlmRole::User, "a"), "a").unwrap();
        repo.delete(&id).unwrap();
        assert!(!repo.exists(&id).unwrap());
        assert!(repo.list_view(&id).unwrap().is_empty());
    }
}
