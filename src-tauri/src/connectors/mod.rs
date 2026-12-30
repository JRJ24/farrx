//! Connectors (S20): MCP servers the USER adds (stdio or Streamable HTTP). The agent can
//! never add, edit or configure one; it only sees the tools they expose, each under the
//! level the user chose (default `dangerous`). The server is untrusted: its output is data.
//!
//! Layout: `validate` (every input), `client` (rmcp transports), `manager` (sessions,
//! secrets, lazy connection), `tool` (one agent tool per MCP tool).

pub mod client;
pub mod manager;
pub mod tool;
pub mod validate;

#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};

use crate::types::RiskLevel;

pub use manager::{ConnectorManager, ConnectorTools};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnectorKind {
    Stdio,
    Http,
}

impl ConnectorKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stdio => "stdio",
            Self::Http => "http",
        }
    }
}

/// An environment variable for a stdio server. Secret ones never carry their value here:
/// it lives in the OS-encrypted store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EnvVar {
    pub name: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub secret: bool,
}

/// What the UI sends to add or update a connector (no secret values).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConnectorInput {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub kind: ConnectorKind,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: Vec<EnvVar>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

/// A stored connector (validated).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connector {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub kind: ConnectorKind,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub env: Vec<EnvVar>,
    pub url: Option<String>,
    pub enabled: bool,
}

/// A tool as announced by the (untrusted) server.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolInfo {
    pub name: String,
    pub description: String,
    pub input_schema: serde_json::Value,
    pub read_only_hint: Option<bool>,
    pub destructive_hint: Option<bool>,
    pub open_world_hint: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvVarView {
    pub name: String,
    /// Empty for secrets.
    pub value: String,
    pub secret: bool,
    /// Secrets only: true when a value is stored ("configurada").
    pub configured: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolView {
    /// Name on the server.
    pub name: String,
    /// Name the agent sees (`mcp_<connector>_<tool>`).
    pub agent_name: String,
    pub description: String,
    /// The level the user chose (default dangerous).
    pub level: RiskLevel,
    /// Server annotations: a SUGGESTION only, the server is untrusted.
    pub read_only_hint: Option<bool>,
    pub destructive_hint: Option<bool>,
    pub open_world_hint: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectorView {
    pub id: String,
    pub name: String,
    pub slug: String,
    pub kind: ConnectorKind,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub env: Vec<EnvVarView>,
    pub url: Option<String>,
    pub enabled: bool,
    /// HTTP only: a bearer key is stored.
    pub api_key_configured: bool,
    pub connected: bool,
    pub last_error: Option<String>,
    pub tools: Vec<ToolView>,
}
