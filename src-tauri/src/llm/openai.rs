//! OpenAI-compatible Chat Completions over raw HTTP + SSE (S1, S28).
//!
//! Works with OpenAI, Gemini, OpenRouter, Groq, Mistral, DeepSeek, xAI, Ollama, LM Studio and
//! any server that speaks the same protocol. Format notes (checked against the providers' docs,
//! see `presets.rs`):
//! - tools go in `tools: [{type: "function", function: {name, description, parameters}}]`;
//! - the model answers with `delta.tool_calls[]` whose JSON `arguments` arrive in fragments,
//!   joined per `index`;
//! - tool results are `role: "tool"` messages. Those cannot carry images, so when a tool result
//!   comes with an image (a screenshot, S26) the image goes in a `role: "user"` message placed
//!   right after the tool messages, as an `image_url` data URL;
//! - usage arrives in a last chunk (`choices: []`) when `stream_options.include_usage` is set.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::anthropic::{CredentialSource, SseParser};
use super::pricing::Price;
use super::types::*;
use super::{LlmProvider, TextHandler};

const MAX_RETRIES: usize = 2;

pub const TOOLS_UNSUPPORTED: &str =
    "Este modelo no admite herramientas; Farrx necesita un modelo con tool calling.";

/// Rough size of an image in tokens, for the usage estimate only.
const IMAGE_TOKENS: u64 = 1500;

#[derive(Debug, Clone)]
pub struct OpenAiConfig {
    pub id: String,
    pub label: String,
    /// Without trailing slash; `/chat/completions` and `/models` are appended.
    pub base_url: String,
    pub max_tokens_field: &'static str,
    pub short_ids: bool,
    pub local: bool,
    pub needs_key: bool,
}

/// A model as listed by a provider.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelInfo {
    pub id: String,
    pub name: Option<String>,
    pub vision: Option<bool>,
    /// Live price per million tokens, when the provider publishes it (OpenRouter).
    pub price: Option<Price>,
}

// ------------------------------------------------------------- request body

/// Provider-neutral ids may come from another provider (history is kept across switches), so
/// they are made safe for the target API. Valid ids stay untouched.
fn normalize_id(id: &str, short: bool) -> String {
    if short {
        if id.len() == 9 && id.chars().all(|c| c.is_ascii_alphanumeric()) {
            return id.to_string();
        }
        // FNV-1a, rendered in base 62 so the same id always maps to the same 9 characters.
        let mut h: u64 = 0xcbf29ce484222325;
        for b in id.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        const A: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
        let mut n = h % 62u64.pow(9);
        let mut out = [b'0'; 9];
        for slot in out.iter_mut().rev() {
            *slot = A[(n % 62) as usize];
            n /= 62;
        }
        return String::from_utf8_lossy(&out).into_owned();
    }
    let clean: String = id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(40)
        .collect();
    if clean.is_empty() {
        "call_0".into()
    } else {
        clean
    }
}

fn image_part(media_type: &str, data: &str) -> Value {
    json!({"type": "image_url", "image_url": {"url": format!("data:{media_type};base64,{data}")}})
}

fn assistant_json(m: &LlmMessage, cfg: &OpenAiConfig) -> Option<Value> {
    let mut text = String::new();
    let mut calls = Vec::new();
    for b in &m.content {
        match b {
            LlmContentBlock::Text { text: t } => text.push_str(t),
            LlmContentBlock::ToolUse { id, name, input } => calls.push(json!({
                "id": normalize_id(id, cfg.short_ids),
                "type": "function",
                "function": {"name": name, "arguments": input.to_string()},
            })),
            _ => {}
        }
    }
    if text.is_empty() && calls.is_empty() {
        return None;
    }
    let mut v = json!({"role": "assistant", "content": text});
    if !calls.is_empty() {
        v["tool_calls"] = Value::Array(calls);
    }
    Some(v)
}

/// A user turn: every tool result first (they must follow the assistant's `tool_calls`
/// contiguously), then one user message with the remaining text and the images.
fn user_json(m: &LlmMessage, cfg: &OpenAiConfig) -> Vec<Value> {
    let mut out = Vec::new();
    let mut parts: Vec<Value> = Vec::new();
    let mut after_result = false;
    for b in &m.content {
        match b {
            LlmContentBlock::ToolResult {
                tool_use_id,
                content,
                is_error,
            } => {
                let content = if *is_error {
                    format!("ERROR: {content}")
                } else {
                    content.clone()
                };
                out.push(json!({
                    "role": "tool",
                    "tool_call_id": normalize_id(tool_use_id, cfg.short_ids),
                    "content": content,
                }));
                after_result = true;
                continue;
            }
            LlmContentBlock::Text { text } => parts.push(json!({"type": "text", "text": text})),
            LlmContentBlock::Image {
                media_type,
                data_base64,
            } => {
                if after_result {
                    parts.push(json!({"type": "text", "text": "Imagen devuelta por la herramienta (resultado anterior):"}));
                }
                parts.push(image_part(media_type, data_base64));
            }
            LlmContentBlock::ToolUse { .. } => {}
        }
        after_result = false;
    }
    if !parts.is_empty() {
        let only_text = parts.iter().all(|p| p["type"] == "text");
        let content = if only_text {
            Value::String(
                parts
                    .iter()
                    .filter_map(|p| p["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
        } else {
            Value::Array(parts)
        };
        out.push(json!({"role": "user", "content": content}));
    }
    out
}

pub fn build_body(req: &LlmRequest, cfg: &OpenAiConfig, include_usage: bool) -> Value {
    let mut messages = vec![json!({"role": "system", "content": req.system})];
    for m in &req.messages {
        match m.role {
            LlmRole::Assistant => messages.extend(assistant_json(m, cfg)),
            LlmRole::User => messages.extend(user_json(m, cfg)),
        }
    }
    let mut body = json!({
        "model": req.model,
        "messages": messages,
        "stream": true,
    });
    body[cfg.max_tokens_field] = json!(req.max_tokens);
    if include_usage {
        body["stream_options"] = json!({"include_usage": true});
    }
    if !req.tools.is_empty() {
        body["tools"] = req
            .tools
            .iter()
            .map(|t| {
                json!({"type": "function", "function": {
                    "name": t.name, "description": t.description, "parameters": t.input_schema}})
            })
            .collect();
    }
    body
}

/// Used only when the server sends no usage. Over-estimates on purpose (3 chars per token) so
/// the spending limit can only trigger early, never late.
pub fn estimate_usage(req: &LlmRequest, output: &[LlmContentBlock]) -> LlmUsage {
    let mut chars = req.system.chars().count() as u64;
    let mut images = 0u64;
    for t in &req.tools {
        chars += (t.name.len() + t.description.len() + t.input_schema.to_string().len()) as u64;
    }
    for m in &req.messages {
        for b in &m.content {
            match b {
                LlmContentBlock::Text { text } => chars += text.chars().count() as u64,
                LlmContentBlock::ToolUse { name, input, .. } => {
                    chars += (name.len() + input.to_string().len()) as u64
                }
                LlmContentBlock::ToolResult { content, .. } => {
                    chars += content.chars().count() as u64
                }
                LlmContentBlock::Image { .. } => images += 1,
            }
        }
    }
    let mut out_chars = 0u64;
    for b in output {
        match b {
            LlmContentBlock::Text { text } => out_chars += text.chars().count() as u64,
            LlmContentBlock::ToolUse { name, input, .. } => {
                out_chars += (name.len() + input.to_string().len()) as u64
            }
            _ => {}
        }
    }
    LlmUsage {
        input_tokens: chars.div_ceil(3) + images * IMAGE_TOKENS,
        output_tokens: out_chars.div_ceil(3).max(1),
        estimated: true,
        ..Default::default()
    }
}

// ------------------------------------------------------- stream accumulation

#[derive(Default)]
struct Call {
    id: String,
    name: String,
    args: String,
}

pub struct OpenAiAccumulator {
    label: String,
    text: String,
    calls: Vec<Call>,
    by_index: HashMap<i64, usize>,
    finish_reason: Option<String>,
    usage: Option<LlmUsage>,
    done: bool,
}

fn is_tools_unsupported(msg: &str) -> bool {
    let l = msg.to_lowercase();
    l.contains("tool")
        && (l.contains("not support")
            || l.contains("unsupported")
            || l.contains("support tool")
            || l.contains("not available"))
}

fn error_detail(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        _ => v
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
    }
}

/// An error object inside a 200 stream.
fn chunk_error(err: &Value, label: &str) -> LlmError {
    let msg = error_detail(err);
    let kind = format!(
        "{} {}",
        err.get("type").and_then(Value::as_str).unwrap_or(""),
        err.get("code")
            .map(|c| c.to_string().trim_matches('"').to_string())
            .unwrap_or_default()
    )
    .to_lowercase();
    if is_tools_unsupported(&msg) {
        return LlmError::fatal(TOOLS_UNSUPPORTED);
    }
    if kind.contains("invalid_api_key") || kind.contains("authentication") || kind.contains("401") {
        return LlmError::fatal(format!("Clave de API inválida para {label}."));
    }
    if kind.contains("rate_limit") || kind.contains("429") {
        return LlmError::retryable(format!("{label} limitó el uso ({msg}). Espera un momento."));
    }
    if kind.contains("overloaded") || kind.contains("server_error") || kind.contains("unavailable")
    {
        return LlmError::retryable(format!("{label} no está disponible ({msg})."));
    }
    LlmError::fatal(format!("{label} devolvió un error: {msg}"))
}

fn finish_tool(call: &Call) -> Result<LlmContentBlock, LlmError> {
    let input = if call.args.trim().is_empty() {
        json!({})
    } else {
        serde_json::from_str(&call.args).map_err(|_| {
            LlmError::fatal(format!(
                "La IA envió parámetros mal formados para la herramienta «{}».",
                call.name
            ))
        })?
    };
    Ok(LlmContentBlock::ToolUse {
        id: call.id.clone(),
        name: call.name.clone(),
        input,
    })
}

impl OpenAiAccumulator {
    pub fn new(label: &str) -> Self {
        Self {
            label: label.to_string(),
            text: String::new(),
            calls: Vec::new(),
            by_index: HashMap::new(),
            finish_reason: None,
            usage: None,
            done: false,
        }
    }

    pub fn usage_seen(&self) -> bool {
        self.usage.is_some()
    }

    fn new_slot(&mut self, index: Option<i64>, id: &str) -> usize {
        self.calls.push(Call {
            id: id.to_string(),
            ..Default::default()
        });
        let slot = self.calls.len() - 1;
        if let Some(i) = index {
            self.by_index.insert(i, slot);
        }
        slot
    }

    /// Streams join fragments by `index`; some servers (Gemini, older Ollama) omit it or repeat
    /// it for parallel calls, so a different non-empty `id` always starts a new call.
    fn slot_for(&mut self, index: Option<i64>, id: &str) -> usize {
        match index {
            Some(i) => match self.by_index.get(&i).copied() {
                Some(s)
                    if id.is_empty() || self.calls[s].id.is_empty() || self.calls[s].id == id =>
                {
                    if self.calls[s].id.is_empty() {
                        self.calls[s].id = id.to_string();
                    }
                    s
                }
                _ => self.new_slot(Some(i), id),
            },
            None => {
                if !id.is_empty() {
                    if let Some(s) = self.calls.iter().position(|c| c.id == id) {
                        return s;
                    }
                    return self.new_slot(None, id);
                }
                match self.calls.len() {
                    0 => self.new_slot(None, ""),
                    n => n - 1,
                }
            }
        }
    }

    fn read_usage(&mut self, u: &Value) {
        let n = |k: &str| u.get(k).and_then(Value::as_u64);
        let (Some(input), Some(output)) = (n("prompt_tokens"), n("completion_tokens")) else {
            return;
        };
        // Cached prompt tokens stay inside `input_tokens`: billed as normal input (conservative).
        self.usage = Some(LlmUsage {
            input_tokens: input,
            output_tokens: output,
            ..Default::default()
        });
    }

    pub fn handle(&mut self, data: &str, on_text: TextHandler<'_>) -> Result<(), LlmError> {
        let data = data.trim();
        if data == "[DONE]" {
            self.done = true;
            return Ok(());
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            return Ok(());
        };
        if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
            return Err(chunk_error(err, &self.label));
        }
        if let Some(u) = v.get("usage").filter(|u| u.is_object()) {
            self.read_usage(u);
        }
        let Some(choice) = v.pointer("/choices/0") else {
            return Ok(());
        };
        if let Some(delta) = choice.get("delta") {
            if let Some(t) = delta.get("content").and_then(Value::as_str) {
                if !t.is_empty() {
                    self.text.push_str(t);
                    on_text(t);
                }
            }
            if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
                for tc in calls {
                    let index = tc.get("index").and_then(Value::as_i64);
                    let id = tc.get("id").and_then(Value::as_str).unwrap_or("");
                    let slot = self.slot_for(index, id);
                    let call = &mut self.calls[slot];
                    if let Some(n) = tc.pointer("/function/name").and_then(Value::as_str) {
                        if call.name.is_empty() {
                            call.name = n.to_string();
                        }
                    }
                    match tc.pointer("/function/arguments") {
                        Some(Value::String(a)) => call.args.push_str(a),
                        Some(o @ Value::Object(_)) => call.args.push_str(&o.to_string()),
                        _ => {}
                    }
                }
            }
        }
        if let Some(r) = choice.get("finish_reason").and_then(Value::as_str) {
            self.finish_reason = Some(r.to_string());
        }
        Ok(())
    }

    pub fn finish(self) -> Result<LlmResponse, LlmError> {
        if !self.done && self.finish_reason.is_none() {
            return Err(LlmError::retryable(
                "La conexión con la IA se interrumpió antes de terminar la respuesta.",
            ));
        }
        let mut content = Vec::new();
        if !self.text.is_empty() {
            content.push(LlmContentBlock::Text { text: self.text });
        }
        let mut n = 0;
        for mut call in self.calls {
            if call.name.is_empty() {
                continue;
            }
            if call.id.is_empty() {
                call.id = format!("call_{n}");
            }
            n += 1;
            content.push(finish_tool(&call)?);
        }
        let has_tools = content
            .iter()
            .any(|b| matches!(b, LlmContentBlock::ToolUse { .. }));
        let stop_reason = if has_tools {
            LlmStopReason::ToolUse
        } else {
            match self.finish_reason.as_deref() {
                None | Some("stop") | Some("tool_calls") | Some("function_call") => {
                    LlmStopReason::EndTurn
                }
                Some("length") => LlmStopReason::MaxTokens,
                Some("content_filter") => LlmStopReason::Refusal,
                Some(_) => LlmStopReason::Other,
            }
        };
        Ok(LlmResponse {
            content,
            stop_reason,
            usage: self.usage.unwrap_or_default(),
        })
    }
}

// ------------------------------------------------------------------- HTTP

pub fn http_error(status: u16, body: &str, label: &str) -> LlmError {
    let detail = serde_json::from_str::<Value>(body)
        .ok()
        .map(|v| {
            let d = v.get("error").map(error_detail).unwrap_or_default();
            if d.is_empty() {
                error_detail(&v)
            } else {
                d
            }
        })
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| body.chars().take(300).collect());
    if matches!(status, 401 | 403) {
        return LlmError::fatal(format!(
            "Clave de API inválida o sin permiso para {label} (HTTP {status})."
        ));
    }
    if matches!(status, 400 | 404 | 422) && is_tools_unsupported(&detail) {
        return LlmError::fatal(TOOLS_UNSUPPORTED);
    }
    match status {
        404 => LlmError::fatal(format!(
            "{label} no encontró el modelo o la dirección (HTTP 404). Revisa el nombre del modelo y la URL base. {detail}"
        )),
        429 => LlmError::retryable(format!(
            "Se alcanzó el límite de uso de {label} (HTTP 429). Espera un momento."
        )),
        500..=599 => LlmError::retryable(format!(
            "{label} no está disponible (HTTP {status})."
        )),
        _ => LlmError::fatal(format!(
            "{label} rechazó la solicitud (HTTP {status}). {detail}"
        )),
    }
}

pub fn build_client() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        // A key must never follow a redirect to another host.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("reqwest client")
}

fn connect_error(cfg: &OpenAiConfig, e: reqwest::Error) -> LlmError {
    let hint = if cfg.local {
        " ¿Está en marcha el servidor local?"
    } else {
        ""
    };
    LlmError::retryable(format!(
        "No se pudo conectar con {} ({}): {}.{hint}",
        cfg.label,
        cfg.base_url,
        e.without_url()
    ))
}

enum Attempt {
    Failed(LlmError),
    /// The server does not know `stream_options`: retry once without it.
    NoStreamOptions,
}

impl From<LlmError> for Attempt {
    fn from(e: LlmError) -> Self {
        Attempt::Failed(e)
    }
}

pub struct OpenAiProvider {
    client: reqwest::Client,
    cfg: OpenAiConfig,
    credential: CredentialSource,
    include_usage: Arc<AtomicBool>,
    backoff: [Duration; MAX_RETRIES],
}

impl OpenAiProvider {
    pub fn new(cfg: OpenAiConfig, credential: CredentialSource) -> Self {
        Self::with_backoff(
            cfg,
            credential,
            [Duration::from_secs(1), Duration::from_secs(3)],
        )
    }

    pub fn with_backoff(
        cfg: OpenAiConfig,
        credential: CredentialSource,
        backoff: [Duration; MAX_RETRIES],
    ) -> Self {
        Self::with_client(
            build_client(),
            cfg,
            credential,
            Arc::new(AtomicBool::new(true)),
            backoff,
        )
    }

    /// `include_usage` is shared so that "this server rejects stream_options" is remembered.
    pub fn with_client(
        client: reqwest::Client,
        cfg: OpenAiConfig,
        credential: CredentialSource,
        include_usage: Arc<AtomicBool>,
        backoff: [Duration; MAX_RETRIES],
    ) -> Self {
        Self {
            client,
            cfg,
            credential,
            include_usage,
            backoff,
        }
    }

    async fn attempt(
        &self,
        key: Option<&str>,
        body: &Value,
        on_text: TextHandler<'_>,
        cancel: &CancellationToken,
    ) -> Result<(LlmResponse, bool), Attempt> {
        let mut rb = self
            .client
            .post(format!("{}/chat/completions", self.cfg.base_url))
            .header("content-type", "application/json")
            .header("accept", "text/event-stream");
        if let Some(k) = key {
            rb = rb.header("authorization", format!("Bearer {k}"));
        }
        let send = rb.body(body.to_string()).send();
        let resp = tokio::select! {
            _ = cancel.cancelled() => return Err(LlmError::cancelled().into()),
            r = send => r.map_err(|e| connect_error(&self.cfg, e))?,
        };
        let status = resp.status();
        if !status.is_success() {
            let text = tokio::select! {
                _ = cancel.cancelled() => return Err(LlmError::cancelled().into()),
                t = resp.text() => t.unwrap_or_default(),
            };
            let l = text.to_lowercase();
            if matches!(status.as_u16(), 400 | 422)
                && body.get("stream_options").is_some()
                && (l.contains("stream_options") || l.contains("include_usage"))
            {
                return Err(Attempt::NoStreamOptions);
            }
            return Err(http_error(status.as_u16(), &text, &self.cfg.label).into());
        }
        let stall = if self.cfg.local {
            // The first token of a local model can take minutes while it loads into memory.
            Duration::from_secs(300)
        } else {
            Duration::from_secs(90)
        };
        let mut stream = resp.bytes_stream();
        let mut parser = SseParser::default();
        let mut acc = OpenAiAccumulator::new(&self.cfg.label);
        loop {
            let next = tokio::select! {
                _ = cancel.cancelled() => return Err(LlmError::cancelled().into()),
                n = tokio::time::timeout(stall, stream.next()) => n,
            };
            match next {
                Err(_) => {
                    return Err(LlmError::retryable(format!(
                        "{} dejó de responder.",
                        self.cfg.label
                    ))
                    .into())
                }
                Ok(None) => break,
                Ok(Some(Err(e))) => {
                    return Err(LlmError::retryable(format!(
                        "Se cortó la conexión con {}: {}",
                        self.cfg.label,
                        e.without_url()
                    ))
                    .into())
                }
                Ok(Some(Ok(chunk))) => {
                    for ev in parser.feed(&chunk) {
                        acc.handle(&ev.data, on_text)?;
                    }
                }
            }
        }
        let seen = acc.usage_seen();
        Ok((acc.finish()?, seen))
    }
}

impl LlmProvider for OpenAiProvider {
    fn id(&self) -> &str {
        &self.cfg.id
    }

    fn label(&self) -> String {
        self.cfg.label.clone()
    }

    fn is_local(&self) -> bool {
        self.cfg.local
    }

    fn stream<'a>(
        &'a self,
        request: &'a LlmRequest,
        on_text: TextHandler<'a>,
        cancel: &'a CancellationToken,
    ) -> BoxFuture<'a, Result<LlmResponse, LlmError>> {
        Box::pin(async move {
            let key = (self.credential)();
            if self.cfg.needs_key && key.is_none() {
                return Err(LlmError::fatal(format!(
                    "Falta la clave de API de {}. Guárdala en Configuración.",
                    self.cfg.label
                )));
            }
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
                let body = build_body(
                    request,
                    &self.cfg,
                    self.include_usage.load(Ordering::SeqCst),
                );
                match self.attempt(key.as_deref(), &body, &tracked, cancel).await {
                    Ok((mut r, seen)) => {
                        if !seen {
                            r.usage = estimate_usage(request, &r.content);
                        }
                        return Ok(r);
                    }
                    Err(Attempt::NoStreamOptions) => {
                        self.include_usage.store(false, Ordering::SeqCst);
                    }
                    // Never retry after text reached the UI: it would be duplicated.
                    Err(Attempt::Failed(e))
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
                    Err(Attempt::Failed(e)) => return Err(e),
                }
            }
        })
    }
}

// ---------------------------------------------------------------- models

fn is_chat_candidate(id: &str) -> bool {
    let l = id.to_lowercase();
    !["embed", "whisper", "tts", "dall-e", "moderation", "rerank"]
        .iter()
        .any(|n| l.contains(n))
}

fn per_mtok(v: &Value) -> Option<f64> {
    let n = v
        .as_str()
        .and_then(|s| s.parse::<f64>().ok())
        .or_else(|| v.as_f64())?;
    (n.is_finite() && n >= 0.0).then_some(n * 1_000_000.0)
}

/// Reads `GET /models`: OpenAI-style `{data: [{id}]}`, with the optional OpenRouter extras
/// (`pricing` per token, `architecture.input_modalities`).
pub fn parse_models(v: &Value, _provider: &str) -> Vec<ModelInfo> {
    let Some(items) = v.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|m| {
            let raw = m.get("id").and_then(Value::as_str)?;
            let id = raw.strip_prefix("models/").unwrap_or(raw).to_string();
            if id.is_empty() || !is_chat_candidate(&id) {
                return None;
            }
            let vision = m
                .pointer("/architecture/input_modalities")
                .and_then(Value::as_array)
                .map(|a| a.iter().any(|x| x.as_str() == Some("image")));
            let price = match (
                m.pointer("/pricing/prompt").and_then(per_mtok),
                m.pointer("/pricing/completion").and_then(per_mtok),
            ) {
                (Some(i), Some(o)) => Some(Price {
                    input_per_mtok: i,
                    output_per_mtok: o,
                }),
                _ => None,
            };
            Some(ModelInfo {
                id,
                name: m.get("name").and_then(Value::as_str).map(str::to_string),
                vision,
                price,
            })
        })
        .collect()
}

/// Lists the models of an OpenAI-compatible server.
pub async fn list_models(
    client: &reqwest::Client,
    cfg: &OpenAiConfig,
    key: Option<&str>,
    provider: &str,
) -> Result<Vec<ModelInfo>, String> {
    if cfg.needs_key && key.is_none() {
        return Err(format!(
            "Falta la clave de API de {}. Guárdala primero.",
            cfg.label
        ));
    }
    let mut rb = client
        .get(format!("{}/models", cfg.base_url))
        .timeout(Duration::from_secs(20));
    if let Some(k) = key {
        rb = rb.header("authorization", format!("Bearer {k}"));
    }
    let resp = rb.send().await.map_err(|e| connect_error(cfg, e).message)?;
    let status = resp.status();
    let text = resp.text().await.unwrap_or_default();
    if !status.is_success() {
        let e = http_error(status.as_u16(), &text, &cfg.label);
        return Err(e.message);
    }
    let v: Value = serde_json::from_str(&text)
        .map_err(|_| format!("{} no devolvió una lista de modelos válida.", cfg.label))?;
    Ok(parse_models(&v, provider))
}
