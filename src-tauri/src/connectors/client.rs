//! MCP client over the official `rmcp` SDK: launches a stdio server as a child process
//! (killed with its whole process tree on close/drop) or talks Streamable HTTP.

use std::process::Stdio;

use rmcp::model::CallToolRequestParams;
use rmcp::service::{Peer, RunningService};
use rmcp::transport::child_process::process_wrap::tokio::CommandWrap;
#[cfg(windows)]
use rmcp::transport::child_process::process_wrap::tokio::CreationFlags;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::{StreamableHttpClientTransport, TokioChildProcess};
use rmcp::{RoleClient, ServiceExt};
use serde_json::{Map, Value};
use tokio::process::Command;

use super::validate::{resolve_command, secret_store_key, trusted_dirs, API_KEY_SECRET};
use super::{Connector, ConnectorKind, ToolInfo};
use crate::secrets::SecretStore;

const MAX_TOOLS: usize = 100;
const MAX_OUTPUT_CHARS: usize = 20_000;

/// Variables copied from the app so a server can start; everything else (including any
/// key the app holds) is NOT inherited.
const BASE_ENV: [&str; 12] = [
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ComSpec",
    "PATHEXT",
    "TEMP",
    "TMP",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramData",
    "USERNAME",
];

/// A live connection. Dropping it closes the transport and kills the child tree.
pub struct Session {
    service: RunningService<RoleClient, ()>,
}

impl Session {
    pub fn peer(&self) -> Peer<RoleClient> {
        self.service.peer().clone()
    }

    pub fn is_closed(&self) -> bool {
        self.service.is_closed()
    }

    /// Closes the transport and waits (bounded) for the child process to be gone.
    pub async fn close(mut self) {
        let _ = self
            .service
            .close_with_timeout(std::time::Duration::from_secs(5))
            .await;
    }
}

fn stdio_command(c: &Connector, secrets: &SecretStore) -> Result<Command, String> {
    let program = resolve_command(c.command.as_deref().unwrap_or(""))?;
    let mut cmd = Command::new(&program);
    cmd.args(&c.args).env_clear();
    for name in BASE_ENV {
        if let Some(v) = std::env::var_os(name) {
            cmd.env(name, v);
        }
    }
    // PATH is rebuilt from trusted folders only, so `npx` finds `node` but nothing planted.
    let mut path: Vec<std::path::PathBuf> = trusted_dirs();
    if let Some(root) = std::env::var_os("SystemRoot").map(std::path::PathBuf::from) {
        path.push(root.join("System32"));
        path.push(root);
    }
    if let Ok(joined) = std::env::join_paths(path) {
        cmd.env("PATH", joined);
    }
    for v in &c.env {
        if v.secret {
            if let Some(value) = secrets.get_named(&secret_store_key(&c.id, &v.name)) {
                cmd.env(&v.name, value);
            }
        } else {
            cmd.env(&v.name, &v.value);
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE") {
        cmd.current_dir(home);
    }
    cmd.kill_on_drop(true);
    Ok(cmd)
}

/// No console window for the server (the app is a GUI program). The creation flag goes
/// through the wrapper because the job object that kills the process tree must know it.
fn wrap_command(cmd: Command) -> CommandWrap {
    #[allow(unused_mut)]
    let mut wrap = CommandWrap::from(cmd);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        wrap.wrap(CreationFlags(CREATE_NO_WINDOW));
    }
    wrap
}

/// Connects and completes the MCP handshake. The caller applies timeout/cancellation.
pub async fn connect(c: &Connector, secrets: &SecretStore) -> Result<Session, String> {
    let fail = |e: String| format!("No se pudo conectar con «{}»: {e}", c.name);
    let service = match c.kind {
        ConnectorKind::Stdio => {
            let cmd = stdio_command(c, secrets).map_err(&fail)?;
            let (transport, _) = TokioChildProcess::builder(wrap_command(cmd))
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| fail(format!("no se pudo iniciar el programa ({e})")))?;
            ().serve(transport)
                .await
                .map_err(|e| fail(format!("el servidor no respondió al saludo MCP ({e})")))?
        }
        ConnectorKind::Http => {
            let url = c.url.as_deref().unwrap_or("");
            let mut config = StreamableHttpClientTransportConfig::with_uri(url.to_string());
            if let Some(key) = secrets.get_named(&secret_store_key(&c.id, API_KEY_SECRET)) {
                config = config.auth_header(key);
            }
            ().serve(StreamableHttpClientTransport::from_config(config))
                .await
                .map_err(|e| fail(format!("el servicio no respondió al saludo MCP ({e})")))?
        }
    };
    Ok(Session { service })
}

fn bool_field(v: &Value, key: &str) -> Option<bool> {
    v.get(key).and_then(Value::as_bool)
}

/// Lists every tool the server announces (bounded), as plain data.
pub async fn list_tools(peer: &Peer<RoleClient>) -> Result<Vec<ToolInfo>, String> {
    let tools = peer
        .list_all_tools()
        .await
        .map_err(|e| format!("No se pudo listar las herramientas: {e}"))?;
    let mut out = Vec::new();
    for t in tools.into_iter().take(MAX_TOOLS) {
        let v = serde_json::to_value(&t).map_err(|e| e.to_string())?;
        let name = v
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if name.is_empty() || name.chars().count() > 128 || name.chars().any(char::is_control) {
            continue;
        }
        let ann = v.get("annotations").cloned().unwrap_or(Value::Null);
        out.push(ToolInfo {
            description: v
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("")
                .chars()
                .filter(|c| !c.is_control() || *c == '\n')
                .take(600)
                .collect(),
            input_schema: v.get("inputSchema").cloned().unwrap_or(Value::Null),
            read_only_hint: bool_field(&ann, "readOnlyHint"),
            destructive_hint: bool_field(&ann, "destructiveHint"),
            open_world_hint: bool_field(&ann, "openWorldHint"),
            name,
        });
    }
    Ok(out)
}

/// Sends one `tools/call`. Dropping the returned future cancels the request on the server.
pub async fn call_tool(
    peer: &Peer<RoleClient>,
    tool: &str,
    args: Map<String, Value>,
) -> Result<(bool, String), String> {
    let mut params = CallToolRequestParams::new(tool.to_string());
    params.arguments = Some(args);
    let result = peer
        .call_tool(params)
        .await
        .map_err(|e| format!("Falló la llamada a la herramienta: {e}"))?;
    let v = serde_json::to_value(&result).map_err(|e| e.to_string())?;
    let is_error = bool_field(&v, "isError").unwrap_or(false);
    Ok((!is_error, render_output(&v)))
}

/// Text of a tool result; non-text parts are summarized, never interpreted.
fn render_output(v: &Value) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(items) = v.get("content").and_then(Value::as_array) {
        for item in items {
            match item.get("type").and_then(Value::as_str) {
                Some("text") => parts.push(
                    item.get("text")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .into(),
                ),
                Some(other) => parts.push(format!("[contenido «{other}» omitido]")),
                None => {}
            }
        }
    }
    if parts.is_empty() {
        if let Some(s) = v.get("structuredContent").filter(|s| !s.is_null()) {
            parts.push(s.to_string());
        }
    }
    let text = parts.join("\n");
    if text.chars().count() > MAX_OUTPUT_CHARS {
        let cut: String = text.chars().take(MAX_OUTPUT_CHARS).collect();
        format!("{cut}\n[respuesta recortada a {MAX_OUTPUT_CHARS} caracteres]")
    } else {
        text
    }
}
