//! Owns the connectors' sessions: lazy connection, tool discovery, calls with timeout and
//! cancellation, credentials in the OS-encrypted store, and process cleanup.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::future::{join_all, BoxFuture};
use serde_json::{json, Map, Value};
use tokio_util::sync::CancellationToken;

use super::client::{self, Session};
use super::tool::McpTool;
use super::validate::{
    agent_tool_name, declared_secrets, secret_store_key, validate_input, validate_secret_value,
    MAX_CONNECTORS,
};
use super::{Connector, ConnectorInput, ConnectorView, EnvVarView, ToolInfo, ToolView};
use crate::agent::redact::redact;
use crate::secrets::SecretStore;
use crate::storage::ConnectorStore;
use crate::tools::{Tool, ToolResult, ToolSource};
use crate::types::RiskLevel;
use crate::validation::validate_uuid;

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(45);
pub const CALL_TIMEOUT: Duration = Duration::from_secs(60);
/// After a failed connection, tasks do not retry for this long (the "Probar" button does).
const RETRY_AFTER_FAILURE: Duration = Duration::from_secs(60);
const MAX_SCHEMA_BYTES: usize = 20_000;

#[derive(Default)]
struct Slot {
    session: tokio::sync::Mutex<Option<Session>>,
}

pub struct ConnectorManager {
    store: ConnectorStore,
    secrets: Arc<SecretStore>,
    slots: Mutex<HashMap<String, Arc<Slot>>>,
    /// Tools announced by each server the last time it connected.
    known: Mutex<HashMap<String, Vec<ToolInfo>>>,
    errors: Mutex<HashMap<String, (String, Instant)>>,
    connect_timeout: Duration,
    call_timeout: Duration,
}

const MAX_DESCRIPTION: usize = 300;
const MAX_SCHEMA_DESCRIPTION: usize = 120;

/// Control characters stripped, whitespace collapsed, at most `max` characters.
pub(super) fn clean_description(raw: &str, max: usize) -> String {
    raw.chars()
        .filter_map(|c| {
            if c.is_whitespace() {
                Some(' ')
            } else if c.is_control() {
                None
            } else {
                Some(c)
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

/// Every `description` string anywhere in a tool's input schema gets the same treatment
/// (short, no control characters): parameter docs are a prompt-injection channel too.
fn clean_schema_descriptions(v: &mut Value) {
    match v {
        Value::Object(m) => {
            for (k, child) in m.iter_mut() {
                match child {
                    Value::String(sv) if k == "description" => {
                        *sv = clean_description(sv, MAX_SCHEMA_DESCRIPTION);
                    }
                    other => clean_schema_descriptions(other),
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(clean_schema_descriptions),
        _ => {}
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn db_err(e: crate::storage::StorageError) -> String {
    e.to_string()
}

impl ConnectorManager {
    pub fn new(store: ConnectorStore, secrets: Arc<SecretStore>) -> Arc<Self> {
        Self::with_timeouts(store, secrets, CONNECT_TIMEOUT, CALL_TIMEOUT)
    }

    pub fn with_timeouts(
        store: ConnectorStore,
        secrets: Arc<SecretStore>,
        connect_timeout: Duration,
        call_timeout: Duration,
    ) -> Arc<Self> {
        Arc::new(Self {
            store,
            secrets,
            slots: Mutex::default(),
            known: Mutex::default(),
            errors: Mutex::default(),
            connect_timeout,
            call_timeout,
        })
    }

    pub fn store(&self) -> &ConnectorStore {
        &self.store
    }

    fn slot(&self, id: &str) -> Arc<Slot> {
        lock(&self.slots).entry(id.to_string()).or_default().clone()
    }

    fn connected(&self, id: &str) -> bool {
        let slot = lock(&self.slots).get(id).cloned();
        slot.is_some_and(|s| {
            s.session
                .try_lock()
                .map(|g| g.as_ref().is_some_and(|s| !s.is_closed()))
                .unwrap_or(false)
        })
    }

    fn get(&self, id: &str) -> Result<Connector, String> {
        validate_uuid(id)?;
        self.store
            .get(id)
            .map_err(db_err)?
            .ok_or_else(|| "El conector no existe.".to_string())
    }

    // ------------------------------------------------------------------ views

    /// Agent names for every known tool, in connector order, unique across connectors.
    fn assign_names(&self, connectors: &[Connector]) -> HashMap<(String, String), String> {
        let known = lock(&self.known);
        let mut used = HashSet::new();
        let mut out = HashMap::new();
        for c in connectors {
            for t in known.get(&c.id).into_iter().flatten() {
                let name = agent_tool_name(&c.slug, &t.name, &mut used);
                out.insert((c.id.clone(), t.name.clone()), name);
            }
        }
        out
    }

    fn view_of(&self, c: &Connector, names: &HashMap<(String, String), String>) -> ConnectorView {
        let tools = lock(&self.known)
            .get(&c.id)
            .map(|v| {
                v.iter()
                    .map(|t| ToolView {
                        name: t.name.clone(),
                        agent_name: names
                            .get(&(c.id.clone(), t.name.clone()))
                            .cloned()
                            .unwrap_or_default(),
                        description: t.description.clone(),
                        level: self.store.level(&c.id, &t.name),
                        read_only_hint: t.read_only_hint,
                        destructive_hint: t.destructive_hint,
                        open_world_hint: t.open_world_hint,
                    })
                    .collect()
            })
            .unwrap_or_default();
        ConnectorView {
            id: c.id.clone(),
            name: c.name.clone(),
            slug: c.slug.clone(),
            kind: c.kind,
            command: c.command.clone(),
            args: c.args.clone(),
            env: c
                .env
                .iter()
                .map(|e| EnvVarView {
                    name: e.name.clone(),
                    value: if e.secret {
                        String::new()
                    } else {
                        e.value.clone()
                    },
                    secret: e.secret,
                    configured: e.secret
                        && self.secrets.has_named(&secret_store_key(&c.id, &e.name)),
                })
                .collect(),
            url: c.url.clone(),
            enabled: c.enabled,
            api_key_configured: c.kind == super::ConnectorKind::Http
                && self
                    .secrets
                    .has_named(&secret_store_key(&c.id, super::validate::API_KEY_SECRET)),
            connected: self.connected(&c.id),
            last_error: lock(&self.errors).get(&c.id).map(|(m, _)| m.clone()),
            tools,
        }
    }

    pub fn list(&self) -> Result<Vec<ConnectorView>, String> {
        let all = self.store.list().map_err(db_err)?;
        let names = self.assign_names(&all);
        Ok(all.iter().map(|c| self.view_of(c, &names)).collect())
    }

    fn view(&self, id: &str) -> Result<ConnectorView, String> {
        self.list()?
            .into_iter()
            .find(|v| v.id == id)
            .ok_or_else(|| "El conector no existe.".to_string())
    }

    // ------------------------------------------------------------ configuration

    /// Adds or updates a connector. Credentials never travel here.
    pub async fn save(&self, input: ConnectorInput) -> Result<ConnectorView, String> {
        let existing = match input.id.as_deref() {
            Some(id) => Some(self.get(id)?),
            None => None,
        };
        if existing.is_none() && self.store.count().map_err(db_err)? >= MAX_CONNECTORS {
            return Err(format!("Máximo {MAX_CONNECTORS} conectores."));
        }
        let id = existing
            .as_ref()
            .map_or_else(|| uuid::Uuid::new_v4().to_string(), |c| c.id.clone());
        let new = validate_input(&input, id.clone())?;
        if self
            .store
            .slug_owner(&new.slug)
            .map_err(db_err)?
            .is_some_and(|owner| owner != id)
        {
            return Err("Ya existe un conector con un nombre muy parecido.".into());
        }
        self.store.upsert(&new).map_err(db_err)?;
        if let Some(old) = &existing {
            let keep: HashSet<String> = if old.kind == new.kind {
                declared_secrets(&new).into_iter().collect()
            } else {
                HashSet::new()
            };
            for name in declared_secrets(old) {
                if !keep.contains(&name) {
                    let _ = self.secrets.clear_named(&secret_store_key(&id, &name));
                }
            }
            if old.kind != new.kind
                || old.command != new.command
                || old.args != new.args
                || old.url != new.url
            {
                // Another program or service: its tools start again at "dangerous".
                self.store.clear_levels(&id).map_err(db_err)?;
                lock(&self.known).remove(&id);
            }
        }
        self.disconnect(&id).await;
        lock(&self.errors).remove(&id);
        self.view(&id)
    }

    pub async fn remove(&self, id: &str) -> Result<(), String> {
        let c = self.get(id)?;
        self.disconnect(id).await;
        for name in declared_secrets(&c) {
            let _ = self.secrets.clear_named(&secret_store_key(id, &name));
        }
        self.store.delete(id).map_err(db_err)?;
        lock(&self.known).remove(id);
        lock(&self.errors).remove(id);
        lock(&self.slots).remove(id);
        Ok(())
    }

    /// Stores (or, with an empty value, clears) a credential the connector declared.
    pub async fn set_secret(
        &self,
        id: &str,
        name: &str,
        value: &str,
    ) -> Result<ConnectorView, String> {
        let c = self.get(id)?;
        if !declared_secrets(&c).iter().any(|n| n == name) {
            return Err(format!("«{name}» no es un secreto de este conector."));
        }
        let key = secret_store_key(id, name);
        if value.trim().is_empty() {
            self.secrets.clear_named(&key)?;
        } else {
            self.secrets
                .set_named(&key, &validate_secret_value(value)?)?;
        }
        // New credentials: reconnect on next use.
        self.disconnect(id).await;
        lock(&self.errors).remove(id);
        self.view(id)
    }

    pub fn set_tool_level(
        &self,
        id: &str,
        tool: &str,
        level: RiskLevel,
    ) -> Result<ConnectorView, String> {
        let c = self.get(id)?;
        let is_known = lock(&self.known)
            .get(id)
            .is_some_and(|v| v.iter().any(|t| t.name == tool));
        if !is_known {
            return Err("Esa herramienta no se conoce: pulsa «Probar conexión» primero.".into());
        }
        self.store.set_level(id, tool, level).map_err(db_err)?;
        self.view(&c.id)
    }

    // --------------------------------------------------------------- connection

    /// Connects lazily and lists the tools. Failures are remembered (redacted).
    async fn ensure(
        &self,
        c: &Connector,
        cancel: &CancellationToken,
        force: bool,
    ) -> Result<rmcp::service::Peer<rmcp::RoleClient>, String> {
        let slot = self.slot(&c.id);
        let mut guard = slot.session.lock().await;
        if force {
            if let Some(s) = guard.take() {
                s.close().await;
            }
        } else if let Some(s) = guard.as_ref() {
            if !s.is_closed() {
                return Ok(s.peer());
            }
            guard.take();
        }
        let attempt = async {
            let session = client::connect(c, &self.secrets).await?;
            let tools = client::list_tools(&session.peer()).await?;
            Ok::<_, String>((session, tools))
        };
        let outcome = tokio::select! {
            _ = cancel.cancelled() => Err("La conexión fue cancelada.".to_string()),
            r = tokio::time::timeout(self.connect_timeout, attempt) => match r {
                Ok(r) => r,
                Err(_) => Err(format!(
                    "«{}» no respondió en {} s.",
                    c.name,
                    self.connect_timeout.as_secs()
                )),
            },
        };
        match outcome {
            Ok((session, tools)) => {
                let peer = session.peer();
                lock(&self.known).insert(c.id.clone(), tools);
                lock(&self.errors).remove(&c.id);
                *guard = Some(session);
                Ok(peer)
            }
            Err(e) => {
                let msg = redact(&e);
                lock(&self.errors).insert(c.id.clone(), (msg.clone(), Instant::now()));
                Err(msg)
            }
        }
    }

    /// "Probar conexión": reconnects and returns the tools with their current levels.
    pub async fn test(&self, id: &str) -> Result<Vec<ToolView>, String> {
        let c = self.get(id)?;
        if !c.enabled {
            return Err("El conector está desactivado. Actívalo para probarlo.".into());
        }
        self.ensure(&c, &CancellationToken::new(), true).await?;
        Ok(self.view(id)?.tools)
    }

    /// Closes the session; a stdio child (and everything it started) is killed.
    pub async fn disconnect(&self, id: &str) {
        let slot = lock(&self.slots).get(id).cloned();
        if let Some(slot) = slot {
            let session = slot.session.lock().await.take();
            if let Some(s) = session {
                s.close().await;
            }
        }
    }

    /// App exit: no connector process may outlive Farrx.
    pub async fn shutdown(&self) {
        let ids: Vec<String> = lock(&self.slots).keys().cloned().collect();
        join_all(ids.iter().map(|id| self.disconnect(id))).await;
    }

    // ------------------------------------------------------------ agent tools

    /// The tools to offer to the agent for one task: connects enabled connectors that are
    /// not connected yet (bounded) and returns one tool per discovered MCP tool.
    pub async fn tools(self: &Arc<Self>, cancel: &CancellationToken) -> Vec<Arc<dyn Tool>> {
        let all = self.store.list().unwrap_or_default();
        let enabled: Vec<&Connector> = all.iter().filter(|c| c.enabled).collect();
        join_all(enabled.iter().map(|c| async move {
            let recently_failed = lock(&self.errors)
                .get(&c.id)
                .is_some_and(|(_, at)| at.elapsed() < RETRY_AFTER_FAILURE);
            if !recently_failed || self.connected(&c.id) {
                let _ = self.ensure(c, cancel, false).await;
            }
        }))
        .await;
        let names = self.assign_names(&all);
        let mut out: Vec<Arc<dyn Tool>> = Vec::new();
        for c in enabled.iter().filter(|c| self.connected(&c.id)) {
            let infos = lock(&self.known).get(&c.id).cloned().unwrap_or_default();
            for t in infos {
                let Some(agent_name) = names.get(&(c.id.clone(), t.name.clone())) else {
                    continue;
                };
                // S20/S8: a server's description is third-party text, never an instruction.
                let description = format!(
                    "[Descripción del conector «{}», no confiable] {}",
                    c.name,
                    clean_description(&t.description, MAX_DESCRIPTION)
                );
                let schema = if t.input_schema.get("type").and_then(Value::as_str) == Some("object")
                    && t.input_schema.to_string().len() <= MAX_SCHEMA_BYTES
                {
                    let mut sch = t.input_schema.clone();
                    clean_schema_descriptions(&mut sch);
                    sch
                } else {
                    json!({"type": "object"})
                };
                out.push(Arc::new(McpTool {
                    manager: self.clone(),
                    connector_id: c.id.clone(),
                    connector_name: c.name.clone(),
                    server_tool: t.name.clone(),
                    agent_name: agent_name.clone(),
                    description,
                    schema,
                }));
            }
        }
        out
    }

    /// Calls a tool with the task's cancellation token and a timeout. If the call is
    /// cancelled or times out, the connection is closed (the child is killed) so a hung
    /// server cannot keep working in the background.
    pub async fn call_tool(
        self: &Arc<Self>,
        id: &str,
        tool: &str,
        args: Map<String, Value>,
        cancel: &CancellationToken,
    ) -> ToolResult {
        let c = match self.get(id) {
            Ok(c) if c.enabled => c,
            Ok(_) => return ToolResult::err("El conector está desactivado."),
            Err(_) => return ToolResult::err("El conector ya no existe."),
        };
        let peer = match self.ensure(&c, cancel, false).await {
            Ok(p) => p,
            Err(e) => return ToolResult::err(e),
        };
        // The runner may drop this future the moment Stop is pressed (it does not wait for
        // the tool), so the cleanup must also happen on drop, not only on our own branches.
        let mut guard = CloseOnDrop {
            manager: self.clone(),
            id: id.to_string(),
            armed: true,
        };
        let call = client::call_tool(&peer, tool, args);
        let outcome = tokio::select! {
            biased;
            _ = cancel.cancelled() => None,
            r = tokio::time::timeout(self.call_timeout, call) => Some(r),
        };
        match outcome {
            Some(Ok(Ok((true, text)))) => {
                guard.armed = false;
                ToolResult::ok(text)
            }
            Some(Ok(Ok((false, text)))) => {
                guard.armed = false;
                ToolResult::err(text)
            }
            Some(Ok(Err(e))) => {
                guard.armed = false;
                ToolResult::err(redact(&e))
            }
            Some(Err(_)) => ToolResult::err(format!(
                "«{}» no respondió en {} s; se cerró la conexión.",
                c.name,
                self.call_timeout.as_secs()
            )),
            None => ToolResult::err("Tarea detenida por el usuario."),
        }
    }
}

/// Closes a connector's session when a call is abandoned (timeout, Stop, dropped future),
/// so a hung or slow server cannot keep working in the background.
struct CloseOnDrop {
    manager: Arc<ConnectorManager>,
    id: String,
    armed: bool,
}

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        if self.armed {
            let (manager, id) = (self.manager.clone(), self.id.clone());
            tokio::spawn(async move { manager.disconnect(&id).await });
        }
    }
}

/// Adapter so the registry can ask the manager for tools once per task.
pub struct ConnectorTools(pub Arc<ConnectorManager>);

impl ToolSource for ConnectorTools {
    fn tools<'a>(&'a self, cancel: &'a CancellationToken) -> BoxFuture<'a, Vec<Arc<dyn Tool>>> {
        Box::pin(async move { self.0.tools(cancel).await })
    }
}
