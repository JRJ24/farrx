//! Provider-neutral LLM types (S1). The agent only talks to these; Anthropic is
//! the first implementation and others can be added behind `LlmProvider`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Stored in the DB as JSON, so the shape is stable: `{"type":"tool_use",...}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum LlmContentBlock {
    Text {
        text: String,
    },
    Image {
        media_type: String,
        data_base64: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        tool_use_id: String,
        content: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        is_error: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LlmRole {
    User,
    Assistant,
}

impl LlmRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Assistant => "assistant",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmMessage {
    pub role: LlmRole,
    pub content: Vec<LlmContentBlock>,
}

impl LlmMessage {
    pub fn user_text(text: &str) -> Self {
        Self {
            role: LlmRole::User,
            content: vec![LlmContentBlock::Text {
                text: text.to_string(),
            }],
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LlmToolSpec {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LlmRequest {
    pub model: String,
    pub system: String,
    pub messages: Vec<LlmMessage>,
    pub tools: Vec<LlmToolSpec>,
    pub max_tokens: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LlmStopReason {
    EndTurn,
    ToolUse,
    MaxTokens,
    Refusal,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LlmUsage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    /// True when the provider sent no usage and the numbers are a local estimate (S28).
    pub estimated: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LlmResponse {
    pub content: Vec<LlmContentBlock>,
    pub stop_reason: LlmStopReason,
    pub usage: LlmUsage,
}

#[derive(Debug, Clone, thiserror::Error)]
#[error("{message}")]
pub struct LlmError {
    pub message: String,
    pub retryable: bool,
    /// True when the request was cancelled by the user (stop button).
    pub cancelled: bool,
}

impl LlmError {
    pub fn fatal(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            retryable: false,
            cancelled: false,
        }
    }
    pub fn retryable(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            retryable: true,
            cancelled: false,
        }
    }
    pub fn cancelled() -> Self {
        Self {
            message: "Cancelado por el usuario.".into(),
            retryable: false,
            cancelled: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn blocks_serialize_with_camel_case_fields() {
        let b = LlmContentBlock::ToolResult {
            tool_use_id: "x".into(),
            content: "ok".into(),
            is_error: false,
        };
        assert_eq!(
            serde_json::to_value(&b).unwrap(),
            json!({"type":"tool_result","toolUseId":"x","content":"ok"})
        );
        let back: LlmContentBlock =
            serde_json::from_value(json!({"type":"tool_use","id":"1","name":"n","input":{}}))
                .unwrap();
        assert_eq!(
            back,
            LlmContentBlock::ToolUse {
                id: "1".into(),
                name: "n".into(),
                input: json!({})
            }
        );
    }
}
