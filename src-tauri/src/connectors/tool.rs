//! One agent tool per MCP tool. The level is the USER's choice (read from the store at
//! every call, so changing it applies at once); the server's annotations never decide it.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use serde_json::Value;

use super::manager::ConnectorManager;
use crate::policy::ToolCategory;
use crate::tools::{Prepared, Tool, ToolCtx, ToolResult};
use crate::types::RiskLevel;

const MAX_ARGS_BYTES: usize = 50_000;

pub struct McpTool {
    pub(super) manager: Arc<ConnectorManager>,
    pub(super) connector_id: String,
    pub(super) connector_name: String,
    pub(super) server_tool: String,
    pub(super) agent_name: String,
    pub(super) description: String,
    pub(super) schema: Value,
}

impl Tool for McpTool {
    fn name(&self) -> &str {
        &self.agent_name
    }

    fn description(&self) -> &str {
        &self.description
    }

    fn level(&self) -> RiskLevel {
        self.manager
            .store()
            .level(&self.connector_id, &self.server_tool)
    }

    fn category(&self) -> ToolCategory {
        ToolCategory::Connector
    }

    /// The server is untrusted: whatever it returns is data (S8).
    fn untrusted_output(&self) -> bool {
        true
    }

    fn json_schema(&self) -> Value {
        self.schema.clone()
    }

    fn prepare(&self, input: &Value) -> Result<Prepared, String> {
        let Some(args) = input.as_object() else {
            return Err("Los parámetros deben ser un objeto JSON.".into());
        };
        let json = serde_json::to_string(args).map_err(|e| e.to_string())?;
        if json.len() > MAX_ARGS_BYTES {
            return Err("Los parámetros son demasiado largos.".into());
        }
        Ok(Prepared {
            input: input.clone(),
            action: format!("Usar {} de {}", self.server_tool, self.connector_name),
            target: self.connector_name.clone(),
            targets: vec![],
            // The purchase guard (S5) reads the tool name and the exact arguments.
            action_text: Some(format!("{} {json}", self.server_tool)),
        })
    }

    fn execute<'a>(
        &'a self,
        prepared: &'a Prepared,
        ctx: &'a ToolCtx,
    ) -> BoxFuture<'a, ToolResult> {
        Box::pin(async move {
            let args = prepared.input.as_object().cloned().unwrap_or_default();
            self.manager
                .call_tool(&self.connector_id, &self.server_tool, args, &ctx.cancel)
                .await
        })
    }
}
