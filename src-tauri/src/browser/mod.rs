//! Bridge to the Node + Playwright sidecar (contract: `sidecar/PROTOCOL.md`).
//!
//! The sidecar starts lazily on first use, speaks NDJSON over stdin/stdout, handles one
//! request at a time and lives inside a Job Object so Stop (S12) kills the whole tree,
//! Edge included. It never decides permissions: the tools check policy first.
//!
//! Node: the bundled `<resources>/node/node.exe` first, then `FARRX_NODE`; only development
//! builds fall back to `node` from PATH (an installed app never runs whatever `node` is on PATH).

mod job;
mod profile;
#[cfg(test)]
pub(crate) mod tests;

use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Value};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};
use tokio_util::sync::CancellationToken;

use job::Job;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Longest stdout line accepted from the sidecar (protocol: 2 MB).
pub const MAX_LINE: usize = 2 * 1024 * 1024;
pub const LOGIN_OPEN_MESSAGE: &str =
    "Cierra la ventana de inicio de sesión del navegador para continuar.";
pub const PROFILE_LOCKED_MESSAGE: &str =
    "El perfil de navegador de Farrx está en uso por otra ventana de Edge. Ciérrala y vuelve a intentarlo.";
pub const MISSING_SIDECAR_MESSAGE: &str =
    "Falta compilar el navegador: npm --prefix sidecar run build";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BrowserError {
    Cancelled,
    Timeout(String),
    LoginOpen,
    /// The browser is busy with a task: the status check must not interrupt it.
    InUse,
    MissingSidecar,
    /// Edge could not start because another Edge instance holds the Farrx profile.
    ProfileLocked,
    Spawn(String),
    Closed,
    Protocol(String),
    Remote {
        code: String,
        message: String,
    },
}

impl std::fmt::Display for BrowserError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => write!(f, "Tarea detenida por el usuario."),
            Self::Timeout(m) => write!(f, "El navegador no respondió a tiempo ({m})."),
            Self::LoginOpen => write!(f, "{LOGIN_OPEN_MESSAGE}"),
            Self::InUse => write!(f, "El navegador está en uso por una tarea. Espera a que termine."),
            Self::MissingSidecar => write!(f, "{MISSING_SIDECAR_MESSAGE}"),
            Self::ProfileLocked => write!(f, "{PROFILE_LOCKED_MESSAGE}"),
            Self::Spawn(m) => write!(f, "No se pudo iniciar el navegador: {m}"),
            Self::Closed => write!(f, "El navegador se cerró de forma inesperada."),
            Self::Protocol(m) => write!(f, "Respuesta no válida del navegador: {m}"),
            Self::Remote { code, message } => match code.as_str() {
                "not_found" => write!(f, "{message} Vuelve a leer la página con web_read para obtener referencias nuevas."),
                _ => write!(f, "{message}"),
            },
        }
    }
}

impl std::error::Error for BrowserError {}

/// `page` of every result that reflects a page.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Page {
    pub url: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub challenge: Option<String>,
}

pub fn page_of(v: &Value) -> Option<Page> {
    serde_json::from_value(v.get("page")?.clone()).ok()
}

#[derive(Clone)]
pub struct BridgeConfig {
    /// Overrides node resolution (default: bundled resource, `FARRX_NODE`, `node` in dev only).
    pub node: Option<String>,
    /// Overrides sidecar resolution (default: resources, `FARRX_SIDECAR`, repo).
    pub sidecar: Option<PathBuf>,
    pub resource_dir: Option<PathBuf>,
    pub profile_dir: PathBuf,
    pub downloads_dir: PathBuf,
    pub ready_timeout: Duration,
    pub request_timeout: Duration,
    pub download_timeout: Duration,
    pub idle_timeout: Duration,
    /// Extra environment for the sidecar and the login window (tests).
    pub env: Vec<(String, String)>,
    /// Overrides the `msedge.exe` lookup (tests).
    pub edge_path: Option<PathBuf>,
    /// Runs Edge without a window (`--headless`; tests only, the app shows the browser).
    pub headless: bool,
    /// Image name of the browser processes that hold the profile (tests use another one).
    pub edge_image: String,
    /// How long `release_profile` waits for a graceful close before terminating (5 s).
    pub release_grace: Duration,
    /// How long the login window must stay gone before its job is terminated (2 s).
    pub login_gone_grace: Duration,
    /// Tells whether any of these pids owns a visible window (tests replace it).
    pub window_probe: Option<WindowProbe>,
}

/// Test seam: does any of these processes own a visible top-level window?
pub type WindowProbe = Arc<dyn Fn(&[u32]) -> bool + Send + Sync>;

/// A login window that never shows a window within this time is treated as closed.
const LOGIN_STARTUP_LIMIT: Duration = Duration::from_secs(30);
const LOGIN_POLL: Duration = Duration::from_millis(250);

impl BridgeConfig {
    pub fn new(profile_dir: PathBuf, downloads_dir: PathBuf) -> Self {
        Self {
            node: None,
            sidecar: None,
            resource_dir: None,
            profile_dir,
            downloads_dir,
            ready_timeout: Duration::from_secs(20),
            request_timeout: Duration::from_secs(45),
            download_timeout: Duration::from_secs(90),
            idle_timeout: Duration::from_secs(300),
            env: vec![],
            edge_path: None,
            headless: false,
            edge_image: profile::EDGE_IMAGE.into(),
            release_grace: Duration::from_secs(5),
            login_gone_grace: Duration::from_secs(2),
            window_probe: None,
        }
    }

    /// Production config: profile in the app data dir, downloads in the system temp dir.
    pub fn for_app(data_dir: &Path, resource_dir: Option<PathBuf>) -> Self {
        let mut c = Self::new(
            data_dir.join("browser-profile"),
            std::env::temp_dir().join("farrx-downloads"),
        );
        c.resource_dir = resource_dir;
        c
    }
}

/// How the sidecar is started. Tasks always get the visible browser; the status check
/// (`probe_session`) must not pop a window: headless, or off-screen when a service refuses headless.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Normal,
    ProbeHeadless,
    ProbeOffscreen,
}

enum Msg {
    Line(String),
    TooLong,
    Eof,
}

/// The login Edge Farrx launched, inside a Job Object so the whole tree ends with the window.
struct LoginWindow {
    child: Child,
    job: Job,
    id: u64,
}

struct Conn {
    child: Child,
    job: Arc<Job>,
    out: std::sync::mpsc::Sender<String>,
    rx: UnboundedReceiver<Msg>,
    next_id: u64,
    last_used: Instant,
    generation: u64,
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.job.kill();
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct BrowserBridge {
    config: BridgeConfig,
    inner: tokio::sync::Mutex<Option<Conn>>,
    killer: Mutex<Option<(u32, Arc<Job>)>>,
    stop: Mutex<CancellationToken>,
    login: Mutex<Option<LoginWindow>>,
    generation: AtomicU64,
    weak_self: Weak<BrowserBridge>,
}

impl BrowserBridge {
    pub fn new(config: BridgeConfig) -> Arc<Self> {
        Arc::new_cyclic(|weak| Self {
            weak_self: weak.clone(),
            config,
            inner: tokio::sync::Mutex::new(None),
            killer: Mutex::new(None),
            stop: Mutex::new(CancellationToken::new()),
            login: Mutex::new(None),
            generation: AtomicU64::new(0),
        })
    }

    pub fn config(&self) -> &BridgeConfig {
        &self.config
    }

    /// True while the manual-login window is open (web tools must refuse).
    pub fn login_open(&self) -> bool {
        let mut g = self.login.lock().unwrap_or_else(|e| e.into_inner());
        match g.as_mut() {
            Some(c) => match c.child.try_wait() {
                Ok(None) => true,
                _ => {
                    *g = None;
                    false
                }
            },
            None => false,
        }
    }

    /// Closes the manual-login window (only used by tests and shutdown).
    pub fn close_login(&self) {
        if let Some(mut c) = self.login.lock().unwrap_or_else(|e| e.into_inner()).take() {
            c.job.kill();
            let _ = c.child.kill();
            let _ = c.child.wait();
        }
    }

    /// Pids of the Edge processes that hold the Farrx profile right now.
    pub fn profile_processes(&self) -> Vec<u32> {
        profile::profile_processes(&self.config.profile_dir, &self.config.edge_image)
    }

    /// Frees the Farrx profile: graceful close, then terminate, of the Edge processes that use
    /// it (and only those). Returns how many were found.
    pub async fn release_profile(&self) -> usize {
        let dir = self.config.profile_dir.clone();
        let image = self.config.edge_image.clone();
        let grace = self.config.release_grace;
        let found =
            tokio::task::spawn_blocking(move || profile::release_profile(&dir, &image, grace))
                .await
                .unwrap_or_default();
        if !found.is_empty() {
            eprintln!(
                "[farrx web] perfil de navegador liberado: {} proceso(s) de Edge cerrados ({found:?})",
                found.len()
            );
        }
        found.len()
    }

    /// Releases the profile when Edge processes hold it and the login window Farrx launched is
    /// not the one open (callers hold no connection to the sidecar).
    async fn release_stale_profile(&self) -> usize {
        if self.login_open() {
            return 0;
        }
        self.release_profile().await
    }

    /// Immediate kill of the sidecar tree from any thread; also interrupts blocking calls
    /// made while preparing a tool. The Stop button calls this (S12).
    pub fn kill(&self) {
        if let Some((_, j)) = self.killer.lock().unwrap_or_else(|e| e.into_inner()).take() {
            j.kill();
        }
        let mut t = self.stop.lock().unwrap_or_else(|e| e.into_inner());
        t.cancel();
        *t = CancellationToken::new();
    }

    fn stop_token(&self) -> CancellationToken {
        self.stop.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Pid of the running sidecar, if any.
    /// Never waits: while a request is in flight the process is, by definition, running.
    pub async fn pid(&self) -> Option<u32> {
        match self.inner.try_lock() {
            Ok(g) => g.as_ref().map(|c| c.child.id()),
            Err(_) => self
                .killer
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .map(|(pid, _)| *pid),
        }
    }

    fn timeout_for(&self, method: &str) -> Duration {
        if method == "download" {
            self.config.download_timeout
        } else {
            self.config.request_timeout
        }
    }

    /// One request with the method's default timeout.
    pub async fn call(
        &self,
        method: &str,
        params: Value,
        cancel: &CancellationToken,
    ) -> Result<Value, BrowserError> {
        self.call_with(method, params, cancel, self.timeout_for(method))
            .await
    }

    /// Synchronous call for `Tool::prepare` (which is not async). Needs a multi-thread
    /// runtime (Tauri's is). Stop interrupts it through `kill()`.
    pub fn call_blocking(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, BrowserError> {
        let handle = tokio::runtime::Handle::try_current()
            .map_err(|_| BrowserError::Protocol("no hay entorno asíncrono".into()))?;
        if handle.runtime_flavor() == tokio::runtime::RuntimeFlavor::CurrentThread {
            return Err(BrowserError::Protocol(
                "el entorno asíncrono no admite esta llamada".into(),
            ));
        }
        let token = self.stop_token();
        tokio::task::block_in_place(|| {
            handle.block_on(self.call_with(method, params, &token, timeout))
        })
    }

    pub async fn call_with(
        &self,
        method: &str,
        params: Value,
        cancel: &CancellationToken,
        timeout: Duration,
    ) -> Result<Value, BrowserError> {
        if self.login_open() {
            return Err(BrowserError::LoginOpen);
        }
        let mut guard = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(BrowserError::Cancelled),
            g = self.inner.lock() => g,
        };
        self.exec(&mut guard, method, params, cancel, timeout, Mode::Normal)
            .await
    }

    /// One request on the connection held by the caller (spawning it if needed).
    async fn exec(
        &self,
        guard: &mut Option<Conn>,
        method: &str,
        params: Value,
        cancel: &CancellationToken,
        timeout: Duration,
        mode: Mode,
    ) -> Result<Value, BrowserError> {
        if self.login_open() {
            return Err(BrowserError::LoginOpen);
        }
        // The runner drops tool futures on Stop (S12): dropping this future mid-request
        // must kill the process too, not just the explicit cancel branch below.
        let mut kill_on_drop = KillOnDrop {
            bridge: self,
            armed: true,
        };
        let mut retried = false;
        let mut relaunched = false;
        loop {
            if guard
                .as_mut()
                .is_some_and(|c| c.child.try_wait().map(|s| s.is_some()).unwrap_or(true))
            {
                *guard = None; // the process died: restart transparently
            }
            if guard.is_none() {
                // Edge left running on the profile by an earlier login window would make the
                // launch fail: free it first.
                self.release_stale_profile().await;
                let conn = self.spawn(mode)?;
                *guard = Some(conn);
                let ready = {
                    let c = guard.as_mut().expect("just set");
                    tokio::select! {
                        biased;
                        _ = cancel.cancelled() => Err(BrowserError::Cancelled),
                        r = tokio::time::timeout(self.config.ready_timeout, wait_ready(c)) => {
                            r.unwrap_or_else(|_| Err(BrowserError::Timeout("arranque".into())))
                        }
                    }
                };
                if let Err(e) = ready {
                    *guard = None;
                    if e == BrowserError::ProfileLocked && !relaunched {
                        relaunched = true; // one retry only
                        self.release_stale_profile().await;
                        continue;
                    }
                    return Err(e);
                }
                self.arm_idle(guard.as_ref().map_or(0, |c| c.generation));
            }
            let c = guard.as_mut().expect("connection present");
            let id = c.next_id;
            c.next_id += 1;
            let line = format!(
                "{}\n",
                json!({"id": id, "method": method, "params": params})
            );
            if c.out.send(line).is_err() {
                *guard = None;
                if !retried {
                    retried = true;
                    continue;
                }
                return Err(BrowserError::Closed);
            }
            let outcome = tokio::select! {
                biased;
                _ = cancel.cancelled() => None,
                r = tokio::time::timeout(timeout, await_reply(c, id)) => Some(r),
            };
            return match outcome {
                None => {
                    *guard = None; // Stop: kill the whole tree right now
                    Err(BrowserError::Cancelled)
                }
                Some(Err(_)) => {
                    *guard = None;
                    Err(BrowserError::Timeout(method.to_string()))
                }
                Some(Ok(Err(e @ BrowserError::Remote { .. }))) => {
                    kill_on_drop.armed = false;
                    c.last_used = Instant::now();
                    Err(e)
                }
                Some(Ok(Err(e))) => {
                    *guard = None;
                    Err(e)
                }
                Some(Ok(Ok(v))) => {
                    kill_on_drop.armed = false;
                    c.last_used = Instant::now();
                    Ok(v)
                }
            };
        }
    }

    /// Status check for one web account (`session_probe`, see PROTOCOL.md): starts a short-lived
    /// sidecar on the dedicated profile, asks it to visit `url` once and closes it again.
    ///
    /// Refuses while the login window is open (profile locked) or a request is in flight.
    /// An idle sidecar is closed first: it would hold the profile. WhatsApp Web refuses headless
    /// browsers, so that one runs headed but off-screen and minimized (`--offscreen`); the rest
    /// run headless. Stop (S12) kills it like any other sidecar.
    pub async fn probe_session(&self, url: &str, kind: &str) -> Result<Value, BrowserError> {
        if self.login_open() {
            return Err(BrowserError::LoginOpen);
        }
        let mut guard = self.inner.try_lock().map_err(|_| BrowserError::InUse)?;
        close_conn(&mut guard).await;
        let mode = if kind == "whatsapp" {
            Mode::ProbeOffscreen
        } else {
            Mode::ProbeHeadless
        };
        let token = self.stop_token();
        let r = self
            .exec(
                &mut guard,
                "session_probe",
                json!({"url": url, "kind": kind}),
                &token,
                Duration::from_secs(50),
                mode,
            )
            .await;
        close_conn(&mut guard).await;
        r
    }

    /// Asks the sidecar to close the browser, then makes sure the tree is gone.
    pub async fn close(&self) {
        let mut guard = self.inner.lock().await;
        close_conn(&mut guard).await;
    }

    pub fn resolve_sidecar(&self) -> Result<PathBuf, BrowserError> {
        if let Some(p) = &self.config.sidecar {
            return exists_or_missing(p.clone());
        }
        exists_or_missing(pick_sidecar(
            std::env::var("FARRX_SIDECAR").ok(),
            self.config.resource_dir.as_deref(),
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("sidecar")
                .join("dist")
                .join("index.js"),
        ))
    }

    fn spawn(&self, mode: Mode) -> Result<Conn, BrowserError> {
        let sidecar = self.resolve_sidecar()?;
        let node = resolve_node(
            self.config.node.clone(),
            std::env::var("FARRX_NODE").ok(),
            self.config.resource_dir.as_deref(),
            !cfg!(debug_assertions),
        )
        .map_err(BrowserError::Spawn)?;
        std::fs::create_dir_all(&self.config.profile_dir)
            .and_then(|_| std::fs::create_dir_all(&self.config.downloads_dir))
            .map_err(|e| BrowserError::Spawn(e.to_string()))?;
        let mut cmd = Command::new(&node);
        cmd.arg(&sidecar)
            .arg("--profile")
            .arg(&self.config.profile_dir)
            .arg("--downloads")
            .arg(&self.config.downloads_dir);
        if self.config.headless || mode == Mode::ProbeHeadless {
            cmd.arg("--headless");
        } else if mode == Mode::ProbeOffscreen {
            cmd.arg("--offscreen");
        }
        cmd.envs(self.config.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                BrowserError::Spawn(
                    "no se encontró Node.js (define FARRX_NODE con la ruta de node.exe o reinstala Farrx)"
                        .into(),
                )
            } else {
                BrowserError::Spawn(e.to_string())
            }
        })?;
        let job = Arc::new(Job::adopt(child.id()));
        *self.killer.lock().unwrap_or_else(|e| e.into_inner()) = Some((child.id(), job.clone()));

        let mut stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let (out, out_rx) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            for line in out_rx {
                if stdin.write_all(line.as_bytes()).is_err() || stdin.flush().is_err() {
                    break;
                }
            }
        });
        let (tx, rx) = unbounded_channel();
        std::thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                let n = (&mut r)
                    .take(MAX_LINE as u64 + 2)
                    .read_until(b'\n', &mut buf);
                let msg = match n {
                    Ok(0) | Err(_) => Msg::Eof,
                    Ok(_) => {
                        let ended = buf.last() == Some(&b'\n');
                        let body = buf.len() - usize::from(ended);
                        if body > MAX_LINE {
                            Msg::TooLong
                        } else if !ended {
                            Msg::Eof
                        } else {
                            Msg::Line(String::from_utf8_lossy(&buf[..body]).into_owned())
                        }
                    }
                };
                let last = !matches!(msg, Msg::Line(_));
                if tx.send(msg).is_err() || last {
                    break;
                }
            }
        });
        Ok(Conn {
            child,
            job,
            out,
            rx,
            next_id: 1,
            last_used: Instant::now(),
            generation: self.generation.fetch_add(1, Ordering::SeqCst) + 1,
        })
    }

    /// Closes the sidecar after `idle_timeout` without requests.
    fn arm_idle(&self, generation: u64) {
        tokio::spawn(idle_monitor(
            self.weak_self.clone(),
            generation,
            self.config.idle_timeout,
        ));
    }

    /// Opens plain Edge (no automation flags) on the dedicated profile so the user can sign
    /// in by hand. The sidecar is closed first: the profile is locked while Edge runs.
    pub async fn open_login(&self, url: Option<String>) -> Result<(), BrowserError> {
        let url = match url {
            Some(u) => {
                let parsed = url::Url::parse(u.trim())
                    .ok()
                    .filter(|p| matches!(p.scheme(), "http" | "https") && p.host_str().is_some())
                    .ok_or_else(|| {
                        BrowserError::Protocol("la dirección debe ser http o https".into())
                    })?;
                parsed.to_string()
            }
            None => "https://accounts.google.com".to_string(),
        };
        let mut guard = self.inner.lock().await;
        // While the login window Farrx launched is open, launching Edge again with the same
        // profile only hands the URL to that window (and exits): the user lands on the service
        // they clicked. The tracked window stays the first one.
        let already_open = self.login_open();
        if !already_open {
            close_conn(&mut guard).await;
            // Edge processes left over from an earlier window (background mode) own the profile:
            // a new launch would forward the URL to them instead of opening a fresh window.
            self.release_profile().await;
        }
        let edge = match &self.config.edge_path {
            Some(p) => p.clone(),
            None => find_edge().ok_or_else(|| {
                BrowserError::Spawn("no se encontró Microsoft Edge instalado".into())
            })?,
        };
        std::fs::create_dir_all(&self.config.profile_dir)
            .map_err(|e| BrowserError::Spawn(e.to_string()))?;
        // `--no-first-run` and `--no-default-browser-check` (Chromium `chrome_switches.h`) keep
        // the welcome page and default-browser prompt from replacing the service page.
        let child = Command::new(edge)
            .arg(format!(
                "--user-data-dir={}",
                self.config.profile_dir.display()
            ))
            .arg("--no-first-run")
            .arg("--no-default-browser-check")
            .arg(url)
            .envs(self.config.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| BrowserError::Spawn(e.to_string()))?;
        if !already_open {
            let id = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
            let job = Job::adopt(child.id());
            *self.login.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(LoginWindow { child, job, id });
            tokio::spawn(watch_login_window(self.weak_self.clone(), id));
        }
        Ok(())
    }

    fn any_visible_window(&self, pids: &[u32]) -> bool {
        match &self.config.window_probe {
            Some(p) => p(pids),
            None => profile::has_visible_window(pids),
        }
    }

    /// Ends the login window with id `id` (if it is still the tracked one): kills its job, then
    /// whatever of the profile survived outside it (Edge children created before the process
    /// joined the job), so the profile is free for the sidecar.
    async fn end_login_window(&self, id: u64) {
        let win = {
            let mut g = self.login.lock().unwrap_or_else(|e| e.into_inner());
            if g.as_ref().is_some_and(|w| w.id == id) {
                g.take()
            } else {
                None
            }
        };
        let Some(mut w) = win else { return };
        w.job.kill();
        let _ = w.child.kill();
        let _ = w.child.wait();
        let dir = self.config.profile_dir.clone();
        let image = self.config.edge_image.clone();
        let _ = tokio::task::spawn_blocking(move || {
            profile::release_profile(&dir, &image, Duration::ZERO)
        })
        .await;
    }
}

/// Watches the login window: when no visible top-level window of the profile's processes is left
/// for `login_gone_grace`, Edge is terminated (it would otherwise linger in the background and
/// keep the profile locked). The tracked child exiting by itself also ends the watch.
async fn watch_login_window(weak: Weak<BrowserBridge>, id: u64) {
    let started = Instant::now();
    let mut seen = false;
    let mut gone_since: Option<Instant> = None;
    loop {
        tokio::time::sleep(LOGIN_POLL).await;
        let Some(bridge) = weak.upgrade() else { return };
        let current = bridge
            .login
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|w| w.id);
        if current != Some(id) {
            return; // closed or replaced
        }
        let alive = bridge.login_open();
        let visible = if alive {
            let dir = bridge.config.profile_dir.clone();
            let image = bridge.config.edge_image.clone();
            let pids =
                tokio::task::spawn_blocking(move || profile::profile_processes(&dir, &image))
                    .await
                    .unwrap_or_default();
            bridge.any_visible_window(&pids)
        } else {
            false
        };
        if visible {
            seen = true;
            gone_since = None;
            continue;
        }
        if !alive {
            // The window's own process ended: free whatever of the profile is still running.
            let dir = bridge.config.profile_dir.clone();
            let image = bridge.config.edge_image.clone();
            let _ = tokio::task::spawn_blocking(move || {
                profile::release_profile(&dir, &image, Duration::ZERO)
            })
            .await;
            return;
        }
        let done = if seen {
            gone_since.get_or_insert_with(Instant::now).elapsed() >= bridge.config.login_gone_grace
        } else {
            started.elapsed() >= LOGIN_STARTUP_LIMIT
        };
        if done {
            bridge.end_login_window(id).await;
            return;
        }
    }
}

struct KillOnDrop<'a> {
    bridge: &'a BrowserBridge,
    armed: bool,
}

impl Drop for KillOnDrop<'_> {
    fn drop(&mut self) {
        if self.armed {
            if let Some((_, j)) = self
                .bridge
                .killer
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
            {
                j.kill();
            }
        }
    }
}

/// Sidecar script: bundled resource, then `FARRX_SIDECAR`, then the repository checkout (dev).
pub fn pick_sidecar(
    env: Option<String>,
    resource_dir: Option<&Path>,
    repo_default: PathBuf,
) -> PathBuf {
    if let Some(r) = resource_dir {
        let p = r.join("sidecar").join("dist").join("index.js");
        if p.exists() {
            return p;
        }
    }
    match env.filter(|p| !p.trim().is_empty()) {
        Some(p) => PathBuf::from(p),
        None => repo_default,
    }
}

/// Node executable: explicit override (tests), the bundled `<resources>/node/node.exe`, then
/// `FARRX_NODE`. `node` from PATH only when `production` is false.
pub fn resolve_node(
    override_node: Option<String>,
    env: Option<String>,
    resource_dir: Option<&Path>,
    production: bool,
) -> Result<String, String> {
    if let Some(n) = override_node {
        return Ok(n);
    }
    if let Some(r) = resource_dir {
        let p = r.join("node").join("node.exe");
        if p.exists() {
            return Ok(p.to_string_lossy().into_owned());
        }
    }
    if let Some(n) = env.filter(|s| !s.trim().is_empty()) {
        return Ok(n);
    }
    if production {
        return Err(
            "Falta Node.js dentro de la instalación de Farrx. Reinstala Farrx (o define FARRX_NODE con la ruta de node.exe)."
                .into(),
        );
    }
    Ok("node".into())
}

fn exists_or_missing(p: PathBuf) -> Result<PathBuf, BrowserError> {
    if p.is_file() {
        Ok(p)
    } else {
        Err(BrowserError::MissingSidecar)
    }
}

/// `msedge.exe` from the Program Files folders (never from PATH).
pub fn find_edge() -> Option<PathBuf> {
    ["ProgramFiles(x86)", "ProgramFiles"]
        .iter()
        .filter_map(std::env::var_os)
        .map(|d| {
            PathBuf::from(d)
                .join("Microsoft")
                .join("Edge")
                .join("Application")
                .join("msedge.exe")
        })
        .find(|p| p.is_file())
}

async fn wait_ready(c: &mut Conn) -> Result<(), BrowserError> {
    loop {
        match c.rx.recv().await {
            None | Some(Msg::Eof) => return Err(BrowserError::Closed),
            Some(Msg::TooLong) => {
                return Err(BrowserError::Protocol("línea demasiado larga".into()))
            }
            Some(Msg::Line(l)) => {
                let v: Value = serde_json::from_str(&l)
                    .map_err(|_| BrowserError::Protocol("línea que no es JSON".into()))?;
                match v.get("event").and_then(Value::as_str) {
                    Some("ready") => return Ok(()),
                    Some("launch_failed")
                        if v.get("reason").and_then(Value::as_str) == Some("profile_locked") =>
                    {
                        return Err(BrowserError::ProfileLocked)
                    }
                    _ => {}
                }
            }
        }
    }
}

/// Waits for the reply with `id`; the result of a failed reply is `Remote`.
async fn await_reply(c: &mut Conn, id: u64) -> Result<Value, BrowserError> {
    loop {
        match c.rx.recv().await {
            None | Some(Msg::Eof) => return Err(BrowserError::Closed),
            Some(Msg::TooLong) => {
                return Err(BrowserError::Protocol("línea de más de 2 MB".into()))
            }
            Some(Msg::Line(l)) => {
                let v: Value = serde_json::from_str(&l)
                    .map_err(|_| BrowserError::Protocol("línea que no es JSON".into()))?;
                if v.get("id").and_then(Value::as_u64) != Some(id) {
                    continue; // events and stale replies
                }
                return match v.get("ok").and_then(Value::as_bool) {
                    Some(true) => Ok(v.get("result").cloned().unwrap_or(Value::Null)),
                    Some(false) => {
                        let e = v.get("error");
                        let text = |k: &str| {
                            e.and_then(|e| e.get(k))
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string()
                        };
                        let message = text("message");
                        Err(BrowserError::Remote {
                            code: text("code"),
                            message: if message.is_empty() {
                                "El navegador no pudo completar la acción.".into()
                            } else {
                                message
                            },
                        })
                    }
                    None => Err(BrowserError::Protocol("falta «ok»".into())),
                };
            }
        }
    }
}

async fn close_conn(guard: &mut Option<Conn>) {
    if let Some(c) = guard.as_mut() {
        let id = c.next_id;
        c.next_id += 1;
        let line = format!("{}\n", json!({"id": id, "method": "close", "params": {}}));
        if c.out.send(line).is_ok() {
            let _ = tokio::time::timeout(Duration::from_secs(3), await_reply(c, id)).await;
        }
    }
    *guard = None; // Drop kills whatever is left
}

async fn idle_monitor(weak: Weak<BrowserBridge>, generation: u64, idle: Duration) {
    let tick = (idle / 4).clamp(Duration::from_millis(20), Duration::from_secs(5));
    loop {
        tokio::time::sleep(tick).await;
        let Some(bridge) = weak.upgrade() else { return };
        let Ok(mut g) = bridge.inner.try_lock() else {
            continue; // busy: not idle
        };
        match g.as_ref() {
            Some(c) if c.generation == generation => {
                if c.last_used.elapsed() >= idle {
                    close_conn(&mut g).await;
                    return;
                }
            }
            _ => return,
        }
    }
}
