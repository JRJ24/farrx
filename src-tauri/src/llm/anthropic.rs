//! Anthropic Messages API over raw HTTP + Server-Sent Events.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::types::*;
use super::{LlmProvider, TextHandler};

pub const API_URL: &str = "https://api.anthropic.com/v1/messages";
pub const MODELS_URL: &str = "https://api.anthropic.com/v1/models?limit=100";
pub const API_VERSION: &str = "2026-10-21";
const MAX_RETRIES: usize = 2;
const STALL_TIMEOUT: Duration = Duration::from_secs(90);

// ---------------------------------------------------------------- SSE framing

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

/// Incremental SSE parser: tolerant to arbitrary chunking, CRLF and comments.
#[derive(Default)]
pub struct SseParser {
    buf: Vec<u8>,
    event: Option<String>,
    data: Vec<String>,
}

impl SseParser {
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
            let mut line: Vec<u8> = self.buf.drain(..=pos).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            let line = String::from_utf8_lossy(&line).into_owned();
            if line.is_empty() {
                if !self.data.is_empty() {
                    out.push(SseEvent {
                        event: self.event.take(),
                        data: self.data.join("\n"),
                    });
                }
                self.event = None;
                self.data.clear();
            } else if line.starts_with(':') {
                // comment / keep-alive
            } else {
                let (field, value) = line.split_once(':').unwrap_or((line.as_str(), ""));
                let value = value.strip_prefix(' ').unwrap_or(value);
                match field {
                    "event" => self.event = Some(value.to_string()),
                    "data" => self.data.push(value.to_string()),
                    _ => {}
                }
            }
        }
        out
    }
}

// ------------------------------------------------------- stream accumulation

enum Block {
    Text(String),
    Tool {
        id: String,
        name: String,
        json: String,
    },
    Ignored,
}

#[derive(Default)]
pub struct StreamAccumulator {
    blocks: BTreeMap<usize, Block>,
    stop_reason: Option<String>,
    usage: LlmUsage,
    done: bool,
}

fn u64_of(v: &Value, field: &str) -> Option<u64> {
    v.get(field).and_then(Value::as_u64)
}

fn api_error(kind: &str, message: &str) -> LlmError {
    match kind {
        "authentication_error" | "permission_error" => LlmError::fatal("Clave de API inválida"),
        "overloaded_error" | "api_error" | "rate_limit_error" => LlmError::retryable(format!(
            "La API de Anthropic está saturada o no disponible ({kind}). {message}"
        )),
        _ => LlmError::fatal(format!(
            "La API de Anthropic devolvió un error ({kind}): {message}"
        )),
    }
}

fn finish_tool(id: &str, name: &str, json: &str) -> Result<LlmContentBlock, LlmError> {
    let input = if json.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(json).map_err(|_| {
            LlmError::fatal(format!(
                "La IA envió parámetros mal formados para la herramienta «{name}»."
            ))
        })?
    };
    Ok(LlmContentBlock::ToolUse {
        id: id.to_string(),
        name: name.to_string(),
        input,
    })
}

impl StreamAccumulator {
    pub fn new() -> Self {
        Self::default()
    }

    fn read_usage(&mut self, u: &Value) {
        if let Some(n) = u64_of(u, "input_tokens") {
            self.usage.input_tokens = n;
        }
        if let Some(n) = u64_of(u, "output_tokens") {
            self.usage.output_tokens = n;
        }
        if let Some(n) = u64_of(u, "cache_read_input_tokens") {
            self.usage.cache_read_tokens = n;
        }
        if let Some(n) = u64_of(u, "cache_creation_input_tokens") {
            self.usage.cache_write_tokens = n;
        }
    }

    /// Handles one SSE `data:` payload. Unknown events and blocks are ignored.
    pub fn handle(&mut self, data: &str, on_text: TextHandler<'_>) -> Result<(), LlmError> {
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            return Ok(());
        };
        let index = v.get("index").and_then(Value::as_u64).map(|i| i as usize);
        match v.get("type").and_then(Value::as_str).unwrap_or("") {
            "message_start" => {
                if let Some(u) = v.pointer("/message/usage") {
                    self.read_usage(u);
                }
            }
            "content_block_start" => {
                let Some(i) = index else { return Ok(()) };
                let block = v.get("content_block").cloned().unwrap_or(Value::Null);
                let b = match block.get("type").and_then(Value::as_str) {
                    Some("text") => {
                        let t = block
                            .get("text")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        if !t.is_empty() {
                            on_text(&t);
                        }
                        Block::Text(t)
                    }
                    Some("tool_use") => Block::Tool {
                        id: block
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        name: block
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        json: String::new(),
                    },
                    _ => Block::Ignored,
                };
                self.blocks.insert(i, b);
            }
            "content_block_delta" => {
                let Some(i) = index else { return Ok(()) };
                let delta = v.get("delta").cloned().unwrap_or(Value::Null);
                match (
                    delta.get("type").and_then(Value::as_str),
                    self.blocks.get_mut(&i),
                ) {
                    (Some("text_delta"), Some(Block::Text(buf))) => {
                        let t = delta.get("text").and_then(Value::as_str).unwrap_or("");
                        if !t.is_empty() {
                            buf.push_str(t);
                            on_text(t);
                        }
                    }
                    (Some("input_json_delta"), Some(Block::Tool { json, .. })) => {
                        json.push_str(
                            delta
                                .get("partial_json")
                                .and_then(Value::as_str)
                                .unwrap_or(""),
                        );
                    }
                    _ => {}
                }
            }
            "content_block_stop" => {
                // Tool input is parsed (and validated as JSON) once the block is complete.
                if let Some(i) = index {
                    if let Some(Block::Tool { id, name, json }) = self.blocks.get(&i) {
                        finish_tool(id, name, json)?;
                    }
                }
            }
            "message_delta" => {
                if let Some(r) = v.pointer("/delta/stop_reason").and_then(Value::as_str) {
                    self.stop_reason = Some(r.to_string());
                }
                if let Some(u) = v.get("usage") {
                    self.read_usage(u);
                }
            }
            "message_stop" => self.done = true,
            "error" => {
                let kind = v
                    .pointer("/error/type")
                    .and_then(Value::as_str)
                    .unwrap_or("error");
                let msg = v
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                return Err(api_error(kind, msg));
            }
            _ => {} // ping and unknown event types
        }
        Ok(())
    }

    pub fn finish(self) -> Result<LlmResponse, LlmError> {
        if !self.done {
            return Err(LlmError::retryable(
                "La conexión con la IA se interrumpió antes de terminar la respuesta.",
            ));
        }
        let mut content = Vec::new();
        for block in self.blocks.into_values() {
            match block {
                Block::Text(t) if !t.is_empty() => content.push(LlmContentBlock::Text { text: t }),
                Block::Tool { id, name, json } => content.push(finish_tool(&id, &name, &json)?),
                _ => {}
            }
        }
        let stop_reason = match self.stop_reason.as_deref() {
            Some("end_turn") | Some("stop_sequence") => LlmStopReason::EndTurn,
            Some("tool_use") => LlmStopReason::ToolUse,
            Some("max_tokens") => LlmStopReason::MaxTokens,
            Some("refusal") => LlmStopReason::Refusal,
            _ => LlmStopReason::Other,
        };
        Ok(LlmResponse {
            content,
            stop_reason,
            usage: self.usage,
        })
    }
}

// ------------------------------------------------------------ request body

fn block_json(b: &LlmContentBlock) -> Value {
    match b {
        LlmContentBlock::Text { text } => json!({"type": "text", "text": text}),
        LlmContentBlock::Image {
            media_type,
            data_base64,
        } => {
            json!({"type": "image", "source": {"type": "base64", "media_type": media_type, "data": data_base64}})
        }
        LlmContentBlock::ToolUse { id, name, input } => {
            json!({"type": "tool_use", "id": id, "name": name, "input": input})
        }
        LlmContentBlock::ToolResult {
            tool_use_id,
            content,
            is_error,
        } => {
            let mut v =
                json!({"type": "tool_result", "tool_use_id": tool_use_id, "content": content});
            if *is_error {
                v["is_error"] = json!(true);
            }
            v
        }
    }
}

/// A message's blocks as API JSON. Images placed right after a `tool_result` are folded into
/// it (its `content` becomes a list of text + image blocks), as the API expects for tool
/// results that carry a screenshot (S26). Any other image stays a top-level block.
fn blocks_json(blocks: &[LlmContentBlock]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::with_capacity(blocks.len());
    let mut i = 0;
    while i < blocks.len() {
        let mut v = block_json(&blocks[i]);
        i += 1;
        if matches!(blocks[i - 1], LlmContentBlock::ToolResult { .. }) {
            let mut images = Vec::new();
            while i < blocks.len() && matches!(blocks[i], LlmContentBlock::Image { .. }) {
                images.push(block_json(&blocks[i]));
                i += 1;
            }
            if !images.is_empty() {
                let text = v["content"].clone();
                let mut parts = vec![json!({"type": "text", "text": text})];
                parts.extend(images);
                v["content"] = Value::Array(parts);
            }
        }
        out.push(v);
    }
    out
}

pub fn build_body(req: &LlmRequest) -> Value {
    let messages: Vec<Value> = req
        .messages
        .iter()
        .map(|m| json!({"role": m.role.as_str(), "content": blocks_json(&m.content)}))
        .collect();
    let mut body = json!({
        "model": req.model,
        "max_tokens": req.max_tokens,
        "system": req.system,
        "messages": messages,
        "stream": true,
    });
    if !req.tools.is_empty() {
        body["tools"] = req
            .tools
            .iter()
            .map(|t| json!({"name": t.name, "description": t.description, "input_schema": t.input_schema}))
            .collect();
    }
    body
}

// ---------------------------------------------------------------- provider

/// Supplies the API credential at call time (read from the encrypted store; never cached here).
pub type CredentialSource = Arc<dyn Fn() -> Option<String> + Send + Sync>;

pub struct AnthropicProvider {
    client: reqwest::Client,
    credential: CredentialSource,
    url: String,
    backoff: [Duration; MAX_RETRIES],
}

impl AnthropicProvider {
    pub fn new(credential: CredentialSource) -> Self {
        Self::with_endpoint(
            credential,
            API_URL.to_string(),
            [Duration::from_secs(1), Duration::from_secs(3)],
        )
    }

    pub fn with_endpoint(
        credential: CredentialSource,
        url: String,
        backoff: [Duration; MAX_RETRIES],
    ) -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .build()
            .expect("reqwest client");
        Self {
            client,
            credential,
            url,
            backoff,
        }
    }

    async fn attempt(
        &self,
        credential: &str,
        body: &Value,
        on_text: TextHandler<'_>,
        cancel: &CancellationToken,
    ) -> Result<LlmResponse, LlmError> {
        let send = self
            .client
            .post(&self.url)
            .header("x-api-key", credential)
            .header("anthropic-version", API_VERSION)
            .header("content-type", "application/json")
            .body(body.to_string())
            .send();
        let resp = tokio::select! {
            _ = cancel.cancelled() => return Err(LlmError::cancelled()),
            r = send => r.map_err(|e| LlmError::retryable(format!("No se pudo conectar con la API de Anthropic: {}", e.without_url())))?,
        };
        let status = resp.status();
        if !status.is_success() {
            let text = tokio::select! {
                _ = cancel.cancelled() => return Err(LlmError::cancelled()),
                t = resp.text() => t.unwrap_or_default(),
            };
            return Err(http_error(status.as_u16(), &text));
        }
        let mut stream = resp.bytes_stream();
        let mut parser = SseParser::default();
        let mut acc = StreamAccumulator::new();
        loop {
            let next = tokio::select! {
                _ = cancel.cancelled() => return Err(LlmError::cancelled()),
                n = tokio::time::timeout(STALL_TIMEOUT, stream.next()) => n,
            };
            match next {
                Err(_) => {
                    return Err(LlmError::retryable(
                        "La API de Anthropic dejó de responder.",
                    ))
                }
                Ok(None) => break,
                Ok(Some(Err(e))) => {
                    return Err(LlmError::retryable(format!(
                        "Se cortó la conexión con la API: {}",
                        e.without_url()
                    )))
                }
                Ok(Some(Ok(chunk))) => {
                    for ev in parser.feed(&chunk) {
                        acc.handle(&ev.data, on_text)?;
                    }
                }
            }
        }
        acc.finish()
    }
}

fn http_error(status: u16, body: &str) -> LlmError {
    let detail = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v.pointer("/error/message")
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_default();
    match status {
        401 | 403 => LlmError::fatal("Clave de API inválida"),
        429 => LlmError::retryable(
            "Se alcanzó el límite de uso de la API (HTTP 429). Espera un momento.",
        ),
        529 => LlmError::retryable("La API de Anthropic está saturada (HTTP 529)."),
        500..=599 => LlmError::retryable(format!(
            "La API de Anthropic no está disponible (HTTP {status})."
        )),
        _ => LlmError::fatal(format!(
            "La API rechazó la solicitud (HTTP {status}). {detail}"
        )),
    }
}

impl LlmProvider for AnthropicProvider {
    fn id(&self) -> &str {
        "anthropic"
    }

    fn stream<'a>(
        &'a self,
        request: &'a LlmRequest,
        on_text: TextHandler<'a>,
        cancel: &'a CancellationToken,
    ) -> BoxFuture<'a, Result<LlmResponse, LlmError>> {
        Box::pin(async move {
            let Some(credential) = (self.credential)() else {
                return Err(LlmError::fatal(
                    "Falta la clave de API. Guárdala en Configuración.",
                ));
            };
            let body = build_body(request);
            let delivered = AtomicBool::new(false);
            let tracked = |s: &str| {
                delivered.store(true, Ordering::SeqCst);
                on_text(s);
            };
            let mut attempt = 0;
            loop {
                if cancel.is_cancelled() {
                    return Err(LlmError::cancelled());
                }
                match self.attempt(&credential, &body, &tracked, cancel).await {
                    Ok(r) => return Ok(r),
                    // Never retry after text reached the UI: it would be duplicated.
                    Err(e)
                        if e.retryable
                            && attempt < MAX_RETRIES
                            && !delivered.load(Ordering::SeqCst) =>
                    {
                        tokio::select! {
                            _ = cancel.cancelled() => return Err(LlmError::cancelled()),
                            _ = tokio::time::sleep(self.backoff[attempt]) => {}
                        }
                        attempt += 1;
                    }
                    Err(e) => return Err(e),
                }
            }
        })
    }
}

/// Lists the models of the Anthropic account (`GET /v1/models`).
pub async fn list_models(
    client: &reqwest::Client,
    key: &str,
) -> Result<Vec<super::openai::ModelInfo>, String> {
    let resp = client
        .get(MODELS_URL)
        .header("x-api-key", key)
        .header("anthropic-version", API_VERSION)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| format!("No se pudo conectar con Anthropic: {}", e.without_url()))?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(http_error(status.as_u16(), &text).message);
    }
    let v: Value = serde_json::from_str(&text)
        .map_err(|_| "Anthropic no devolvió una lista de modelos válida.".to_string())?;
    Ok(v.get("data")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|m| {
                    Some(super::openai::ModelInfo {
                        id: m.get("id")?.as_str()?.to_string(),
                        name: m
                            .get("display_name")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        vision: Some(true),
                        price: None,
                    })
                })
                .collect()
        })
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn run(events: &[&str]) -> (Result<LlmResponse, LlmError>, String) {
        let text = Mutex::new(String::new());
        let on_text = |s: &str| text.lock().unwrap().push_str(s);
        let mut acc = StreamAccumulator::new();
        for e in events {
            if let Err(err) = acc.handle(e, &on_text) {
                return (Err(err), text.into_inner().unwrap());
            }
        }
        (acc.finish(), text.into_inner().unwrap())
    }

    const START: &str = r#"{"type":"message_start","message":{"id":"m","usage":{"input_tokens":25,"output_tokens":1}}}"#;

    #[test]
    fn parser_handles_split_chunks_crlf_comments_and_multiline_data() {
        let mut p = SseParser::default();
        let mut evs = p.feed(b"event: pi");
        evs.extend(p.feed(b"ng\r\ndata: {\"type\":\"ping\"}\r\n\r\n: keep-alive\n"));
        evs.extend(p.feed(b"event: x\ndata: a\ndata: b\n\n"));
        assert_eq!(
            evs,
            vec![
                SseEvent {
                    event: Some("ping".into()),
                    data: "{\"type\":\"ping\"}".into()
                },
                SseEvent {
                    event: Some("x".into()),
                    data: "a\nb".into()
                },
            ]
        );
    }

    #[test]
    fn parser_keeps_multibyte_characters_split_across_chunks() {
        let mut p = SseParser::default();
        let bytes = "data: {\"t\":\"ñ\"}\n\n".as_bytes();
        let cut = bytes.iter().position(|&b| b == 0xC3).unwrap() + 1;
        let mut evs = p.feed(&bytes[..cut]);
        evs.extend(p.feed(&bytes[cut..]));
        assert_eq!(evs[0].data, "{\"t\":\"ñ\"}");
    }

    #[test]
    fn accumulates_text_deltas_stop_reason_and_usage() {
        let (r, text) = run(&[
            START,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
            r#"{"type":"ping"}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Ho"}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"la"}}"#,
            r#"{"type":"content_block_stop","index":0}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":15}}"#,
            r#"{"type":"message_stop"}"#,
        ]);
        let r = r.unwrap();
        assert_eq!(text, "Hola");
        assert_eq!(
            r.content,
            vec![LlmContentBlock::Text {
                text: "Hola".into()
            }]
        );
        assert_eq!(r.stop_reason, LlmStopReason::EndTurn);
        assert_eq!((r.usage.input_tokens, r.usage.output_tokens), (25, 15));
    }

    #[test]
    fn tool_use_with_split_partial_json_is_parsed_at_stop() {
        let (r, text) = run(&[
            START,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Voy"}}"#,
            r#"{"type":"content_block_stop","index":0}"#,
            r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_1","name":"plan_set","input":{}}}"#,
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":""}}"#,
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"steps\": [\"uno"}}"#,
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"\", \"dos\"]}"}}"#,
            r#"{"type":"content_block_stop","index":1}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":40}}"#,
            r#"{"type":"message_stop"}"#,
        ]);
        let r = r.unwrap();
        assert_eq!(text, "Voy");
        assert_eq!(r.stop_reason, LlmStopReason::ToolUse);
        assert_eq!(
            r.content[1],
            LlmContentBlock::ToolUse {
                id: "toolu_1".into(),
                name: "plan_set".into(),
                input: json!({"steps": ["uno", "dos"]})
            }
        );
    }

    #[test]
    fn empty_tool_input_becomes_an_empty_object() {
        let (r, _) = run(&[
            START,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"t","name":"n","input":{}}}"#,
            r#"{"type":"content_block_stop","index":0}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"tool_use"},"usage":{"output_tokens":1}}"#,
            r#"{"type":"message_stop"}"#,
        ]);
        assert_eq!(
            r.unwrap().content,
            vec![LlmContentBlock::ToolUse {
                id: "t".into(),
                name: "n".into(),
                input: json!({})
            }]
        );
    }

    #[test]
    fn malformed_tool_json_is_a_fatal_error() {
        let (r, _) = run(&[
            START,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":"t","name":"n","input":{}}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":"{\"a\":"}}"#,
            r#"{"type":"content_block_stop","index":0}"#,
        ]);
        let e = r.unwrap_err();
        assert!(!e.retryable);
        assert!(e.message.contains("mal formados"), "{}", e.message);
    }

    #[test]
    fn error_events_map_to_retryable_or_fatal() {
        let (r, _) = run(&[
            START,
            r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#,
        ]);
        assert!(r.unwrap_err().retryable);
        let (r, _) =
            run(&[r#"{"type":"error","error":{"type":"authentication_error","message":"x"}}"#]);
        let e = r.unwrap_err();
        assert!(!e.retryable);
        assert_eq!(e.message, "Clave de API inválida");
        let (r, _) =
            run(&[r#"{"type":"error","error":{"type":"invalid_request_error","message":"mal"}}"#]);
        let e = r.unwrap_err();
        assert!(!e.retryable && e.message.contains("mal"));
    }

    #[test]
    fn unknown_events_blocks_and_deltas_are_ignored() {
        let (r, text) = run(&[
            START,
            r#"{"type":"future_event","x":1}"#,
            r#"not json at all"#,
            r#"{"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hmm"}}"#,
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"signature_delta","signature":"s"}}"#,
            r#"{"type":"content_block_stop","index":0}"#,
            r#"{"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#,
            r#"{"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"ok"}}"#,
            r#"{"type":"message_delta","delta":{"stop_reason":"max_tokens"},"usage":{"output_tokens":3}}"#,
            r#"{"type":"message_stop"}"#,
        ]);
        let r = r.unwrap();
        assert_eq!(text, "ok");
        assert_eq!(r.content.len(), 1);
        assert_eq!(r.stop_reason, LlmStopReason::MaxTokens);
    }

    #[test]
    fn truncated_stream_is_retryable() {
        let (r, _) = run(&[START]);
        assert!(r.unwrap_err().retryable);
    }

    #[test]
    fn request_body_follows_the_messages_api() {
        let req = LlmRequest {
            model: "claude-sonnet-5-6".into(),
            system: "sys".into(),
            messages: vec![
                LlmMessage::user_text("hola"),
                LlmMessage {
                    role: LlmRole::User,
                    content: vec![LlmContentBlock::ToolResult {
                        tool_use_id: "t".into(),
                        content: "x".into(),
                        is_error: true,
                    }],
                },
            ],
            tools: vec![LlmToolSpec {
                name: "n".into(),
                description: "d".into(),
                input_schema: json!({"type":"object"}),
            }],
            max_tokens: 100,
        };
        let b = build_body(&req);
        assert_eq!(b["stream"], json!(true));
        assert_eq!(b["system"], json!("sys"));
        assert_eq!(b["tools"][0]["input_schema"], json!({"type":"object"}));
        assert_eq!(
            b["messages"][1]["content"][0],
            json!({"type":"tool_result","tool_use_id":"t","content":"x","is_error":true})
        );
    }

    #[test]
    fn images_after_a_tool_result_travel_inside_it() {
        let img = |d: &str| LlmContentBlock::Image {
            media_type: "image/png".into(),
            data_base64: d.into(),
        };
        let tr = |id: &str, c: &str| LlmContentBlock::ToolResult {
            tool_use_id: id.into(),
            content: c.into(),
            is_error: false,
        };
        let req = LlmRequest {
            model: "m".into(),
            system: "s".into(),
            messages: vec![LlmMessage {
                role: LlmRole::User,
                content: vec![tr("a", "Captura"), img("AAAA"), tr("b", "x"), img("BBBB")],
            }],
            tools: vec![],
            max_tokens: 10,
        };
        let b = build_body(&req);
        let content = b["messages"][0]["content"].as_array().unwrap();
        assert_eq!(content.len(), 2, "images are folded into the tool_result");
        assert_eq!(
            content[0],
            json!({"type":"tool_result","tool_use_id":"a","content":[
                {"type":"text","text":"Captura"},
                {"type":"image","source":{"type":"base64","media_type":"image/png","data":"AAAA"}}
            ]})
        );
        assert_eq!(content[1]["content"][1]["source"]["data"], json!("BBBB"));
    }

    #[test]
    fn a_standalone_image_stays_a_top_level_block() {
        let req = LlmRequest {
            model: "m".into(),
            system: "s".into(),
            messages: vec![LlmMessage {
                role: LlmRole::User,
                content: vec![LlmContentBlock::Image {
                    media_type: "image/png".into(),
                    data_base64: "AAAA".into(),
                }],
            }],
            tools: vec![],
            max_tokens: 10,
        };
        let b = build_body(&req);
        assert_eq!(b["messages"][0]["content"][0]["type"], json!("image"));
    }

    #[test]
    fn http_status_mapping() {
        assert_eq!(http_error(401, "").message, "Clave de API inválida");
        assert!(http_error(429, "").retryable);
        assert!(http_error(529, "").retryable);
        assert!(http_error(503, "").retryable);
        let e = http_error(
            400,
            r#"{"error":{"type":"invalid_request_error","message":"bad"}}"#,
        );
        assert!(!e.retryable && e.message.contains("bad"));
    }

    /// Minimal HTTP server: answers each connection with the next canned response.
    async fn serve(responses: Vec<(u16, String)>) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1/messages", listener.local_addr().unwrap());
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let seen2 = seen.clone();
        tokio::spawn(async move {
            for (status, body) in responses {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = vec![0u8; 65536];
                let mut got = Vec::new();
                loop {
                    let n = sock.read(&mut buf).await.unwrap();
                    got.extend_from_slice(&buf[..n]);
                    let s = String::from_utf8_lossy(&got).to_string();
                    if let Some(h) = s.find("\r\n\r\n") {
                        let len = s[..h]
                            .lines()
                            .find_map(|l| {
                                l.to_lowercase()
                                    .strip_prefix("content-length: ")
                                    .and_then(|v| v.trim().parse::<usize>().ok())
                            })
                            .unwrap_or(0);
                        if got.len() >= h + 4 + len {
                            break;
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
                seen2
                    .lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&got).to_string());
                let head = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                sock.write_all(head.as_bytes()).await.unwrap();
                sock.write_all(body.as_bytes()).await.unwrap();
                let _ = sock.shutdown().await;
            }
        });
        (url, seen)
    }

    fn provider(url: String, credential: Option<&str>) -> AnthropicProvider {
        let credential = credential.map(str::to_string);
        AnthropicProvider::with_endpoint(
            Arc::new(move || credential.clone()),
            url,
            [Duration::from_millis(5), Duration::from_millis(5)],
        )
    }

    fn req() -> LlmRequest {
        LlmRequest {
            model: "m".into(),
            system: "s".into(),
            messages: vec![LlmMessage::user_text("hi")],
            tools: vec![],
            max_tokens: 10,
        }
    }

    const OK_SSE: &str = "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":3,\"output_tokens\":1}}}\n\nevent: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\nevent: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hola\"}}\n\nevent: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":2}}\n\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";

    #[tokio::test]
    async fn http_401_is_an_invalid_key_error_without_retries() {
        let (url, seen) = serve(vec![(
            401,
            r#"{"error":{"type":"authentication_error","message":"x"}}"#.into(),
        )])
        .await;
        let e = provider(url, Some("k"))
            .stream(&req(), &|_| {}, &CancellationToken::new())
            .await
            .unwrap_err();
        assert_eq!(e.message, "Clave de API inválida");
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn retries_overloaded_responses_then_succeeds_and_sends_required_headers() {
        let (url, seen) = serve(vec![
            (529, "{}".into()),
            (500, "{}".into()),
            (200, OK_SSE.into()),
        ])
        .await;
        let text = Mutex::new(String::new());
        let r = provider(url, Some("test-credential"))
            .stream(
                &req(),
                &|s| text.lock().unwrap().push_str(s),
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        assert_eq!(*text.lock().unwrap(), "Hola");
        assert_eq!(r.usage.output_tokens, 2);
        let reqs = seen.lock().unwrap();
        assert_eq!(reqs.len(), 3);
        let lower = reqs[2].to_lowercase();
        assert!(lower.contains("x-api-key: test-credential"));
        assert!(lower.contains(&format!("anthropic-version: {API_VERSION}")));
        assert!(lower.contains("\"stream\":true"));
    }

    #[tokio::test]
    async fn gives_up_after_two_retries() {
        let (url, seen) = serve(vec![
            (529, "{}".into()),
            (529, "{}".into()),
            (529, "{}".into()),
            (200, OK_SSE.into()),
        ])
        .await;
        let e = provider(url, Some("k"))
            .stream(&req(), &|_| {}, &CancellationToken::new())
            .await
            .unwrap_err();
        assert!(e.retryable);
        assert_eq!(seen.lock().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn missing_credential_fails_before_any_request() {
        let e = provider("http://127.0.0.1:1/".into(), None)
            .stream(&req(), &|_| {}, &CancellationToken::new())
            .await
            .unwrap_err();
        assert!(e.message.contains("clave de API"));
    }

    #[tokio::test]
    async fn cancellation_interrupts_a_pending_request() {
        // A server that accepts but never answers.
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (_s, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_secs(30)).await;
        });
        let cancel = CancellationToken::new();
        let c2 = cancel.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            c2.cancel();
        });
        let p = provider(url, Some("k"));
        let started = std::time::Instant::now();
        let e = p.stream(&req(), &|_| {}, &cancel).await.unwrap_err();
        assert!(e.cancelled);
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}
