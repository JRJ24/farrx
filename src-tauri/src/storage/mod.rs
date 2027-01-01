//! Local SQLite persistence (S2, S13): settings, history, audit and egress logs.

pub mod audit;
pub mod connectors;
pub mod conversations;
pub mod db;
pub mod memories;
pub mod routines;
pub mod settings;
pub mod web_accounts;

pub use audit::{AuditInput, AuditRepo};
pub use connectors::ConnectorStore;
pub use conversations::ConversationsRepo;
pub use db::{now_iso, open_database, open_memory, Db};
pub use memories::MemoryRepo;
pub use routines::RoutinesRepo;
pub use settings::{SettingsPatch, SettingsRepo};
pub use web_accounts::WebAccountsRepo;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("Error en la base de datos local: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("{0}")]
    Invalid(String),
}
