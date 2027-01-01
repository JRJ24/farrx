//! Web accounts of the Conectores screen (S7, S19, S29): the four built-in services plus
//! third-party sites the user adds. Each one has its own sign-in, its own allowed-domain entry
//! and its own status check.
//!
//! Farrx never sees passwords: signing in happens in a plain Edge window on the dedicated
//! profile (no automation), and the status check only reports whether that profile is signed in.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use url::Url;

use crate::browser::{BrowserBridge, BrowserError};
use crate::policy::purchase::is_financial_url_with;
use crate::storage::db::now_iso;
use crate::storage::settings::is_valid_domain;
use crate::storage::web_accounts::AccountRow;
use crate::storage::{SettingsRepo, WebAccountsRepo};
use crate::types::{AllowedDomain, Settings};

#[cfg(test)]
mod tests;

const PURCHASE_MESSAGE: &str =
    "Las compras, los pagos y las operaciones bancarias están bloqueados.";
pub const TASK_RUNNING_MESSAGE: &str = "Hay una tarea en curso que puede estar usando el navegador. Espera a que termine o deténla para verificar.";
const MAX_URL: usize = 2000;
const MAX_DETAIL: usize = 160;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Gmail,
    Drive,
    Asana,
    Whatsapp,
    Custom,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Gmail => "gmail",
            Kind::Drive => "drive",
            Kind::Asana => "asana",
            Kind::Whatsapp => "whatsapp",
            Kind::Custom => "custom",
        }
    }

    /// The `kind` of `session_probe` (Gmail and Drive share the Google session).
    fn probe_kind(self) -> &'static str {
        match self {
            Kind::Gmail | Kind::Drive => "google",
            Kind::Asana => "asana",
            Kind::Whatsapp => "whatsapp",
            Kind::Custom => "custom",
        }
    }
}

struct Builtin {
    kind: Kind,
    name: &'static str,
    url: &'static str,
    domain: &'static str,
}

const BUILTINS: [Builtin; 4] = [
    Builtin {
        kind: Kind::Gmail,
        name: "Gmail",
        url: "https://mail.google.com/",
        domain: "mail.google.com",
    },
    Builtin {
        kind: Kind::Drive,
        name: "Google Drive",
        url: "https://drive.google.com/",
        domain: "drive.google.com",
    },
    Builtin {
        kind: Kind::Asana,
        name: "Asana",
        url: "https://app.asana.com/",
        domain: "app.asana.com",
    },
    Builtin {
        kind: Kind::Whatsapp,
        name: "WhatsApp Web",
        url: "https://web.whatsapp.com/",
        domain: "web.whatsapp.com",
    },
];

/// A resolved account (built-in or added by the user).
struct Account {
    id: String,
    name: String,
    kind: Kind,
    url: String,
    host: String,
}

impl Account {
    fn builtin(b: &Builtin) -> Self {
        Self {
            id: b.kind.as_str().into(),
            name: b.name.into(),
            kind: b.kind,
            url: b.url.into(),
            host: b.domain.into(),
        }
    }

    fn custom(r: AccountRow) -> Self {
        Self {
            id: r.id,
            name: r.name,
            kind: Kind::Custom,
            url: r.url,
            host: r.host,
        }
    }

    fn builtin_flag(&self) -> bool {
        self.kind != Kind::Custom
    }
}

/// What the Conectores screen shows for one account. No cookies, no page text (S9).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    pub id: String,
    pub name: String,
    /// `gmail`, `drive`, `asana`, `whatsapp` or `custom`.
    pub kind: String,
    pub url: String,
    pub domain: String,
    pub builtin: bool,
    /// WhatsApp Web is always read-only (S16).
    pub read_only_fixed: bool,
    pub allowed: bool,
    pub allowed_read_only: Option<bool>,
    /// `unverified`, `connected`, `no_session` or `error`.
    pub status: String,
    /// For `error`: why the check failed.
    pub detail: Option<String>,
    pub checked_at: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddInput {
    pub name: String,
    pub url: String,
    pub read_only: bool,
}

/// Maps a `session_probe` result to (status, detail). `loggedIn: null` means "could not tell".
pub fn status_from_probe(v: &Value) -> (&'static str, Option<String>) {
    match v.get("loggedIn") {
        Some(Value::Bool(true)) => ("connected", None),
        Some(Value::Bool(false)) => ("no_session", None),
        Some(Value::Null) => {
            let reason = v
                .get("reason")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|r| !r.is_empty())
                .unwrap_or("No se pudo determinar el estado de la sesión.");
            ("error", Some(reason.chars().take(MAX_DETAIL).collect()))
        }
        _ => ("error", Some("Respuesta no válida del navegador.".into())),
    }
}

fn storage(e: crate::storage::StorageError) -> String {
    e.to_string()
}

fn validate_id(id: &str) -> Result<(), String> {
    if BUILTINS.iter().any(|b| b.kind.as_str() == id) {
        return Ok(());
    }
    crate::validation::validate_uuid(id)
}

pub struct WebAccounts {
    settings: SettingsRepo,
    repo: WebAccountsRepo,
    browser: Arc<BrowserBridge>,
    /// Services opened in the login window that the user has not closed yet.
    opened: Mutex<Vec<String>>,
    watching: Mutex<bool>,
}

impl WebAccounts {
    pub fn new(
        settings: SettingsRepo,
        repo: WebAccountsRepo,
        browser: Arc<BrowserBridge>,
    ) -> Arc<Self> {
        Arc::new(Self {
            settings,
            repo,
            browser,
            opened: Mutex::new(vec![]),
            watching: Mutex::new(false),
        })
    }

    fn accounts(&self) -> Result<Vec<Account>, String> {
        let mut v: Vec<Account> = BUILTINS.iter().map(Account::builtin).collect();
        v.extend(
            self.repo
                .list()
                .map_err(storage)?
                .into_iter()
                .map(Account::custom),
        );
        Ok(v)
    }

    fn resolve(&self, id: &str) -> Result<Account, String> {
        validate_id(id)?;
        if let Some(b) = BUILTINS.iter().find(|b| b.kind.as_str() == id) {
            return Ok(Account::builtin(b));
        }
        self.repo
            .get(id)
            .map_err(storage)?
            .map(Account::custom)
            .ok_or_else(|| "Cuenta no encontrada.".to_string())
    }

    fn view(
        &self,
        a: &Account,
        settings: &Settings,
        statuses: &std::collections::HashMap<String, crate::storage::web_accounts::StatusRow>,
    ) -> AccountView {
        let entry = settings
            .allowed_domains
            .iter()
            .filter(|d| a.host == d.domain || a.host.ends_with(&format!(".{}", d.domain)))
            .max_by_key(|d| d.domain.len());
        let st = statuses.get(&a.id);
        AccountView {
            id: a.id.clone(),
            name: a.name.clone(),
            kind: a.kind.as_str().into(),
            url: a.url.clone(),
            domain: a.host.clone(),
            builtin: a.builtin_flag(),
            read_only_fixed: a.kind == Kind::Whatsapp,
            allowed: entry.is_some(),
            allowed_read_only: entry.map(|d| d.read_only),
            status: st.map_or("unverified", |s| s.status.as_str()).to_string(),
            detail: st.and_then(|s| s.detail.clone()),
            checked_at: st.map(|s| s.checked_at.clone()),
        }
    }

    fn view_of(&self, id: &str) -> Result<AccountView, String> {
        let a = self.resolve(id)?;
        Ok(self.view(
            &a,
            &self.settings.get(),
            &self.repo.statuses().map_err(storage)?,
        ))
    }

    pub fn list(&self) -> Result<Vec<AccountView>, String> {
        let settings = self.settings.get();
        let statuses = self.repo.statuses().map_err(storage)?;
        Ok(self
            .accounts()?
            .iter()
            .map(|a| self.view(a, &settings, &statuses))
            .collect())
    }

    /// Adds the host to `allowedDomains` with this level, replacing an entry of the same domain.
    /// Goes through the validated settings path.
    fn set_domain(&self, domain: &str, read_only: bool) -> Result<(), String> {
        let mut list = self.settings.get().allowed_domains;
        match list.iter_mut().find(|d| d.domain == domain) {
            Some(d) => d.read_only = read_only,
            None => list.push(AllowedDomain {
                domain: domain.into(),
                read_only,
            }),
        }
        self.settings
            .update(json!({ "allowedDomains": list }))
            .map(|_| ())
            .map_err(storage)
    }

    fn remove_domain(&self, domain: &str) -> Result<(), String> {
        let mut list = self.settings.get().allowed_domains;
        let before = list.len();
        list.retain(|d| d.domain != domain);
        if list.len() == before {
            return Ok(());
        }
        self.settings
            .update(json!({ "allowedDomains": list }))
            .map(|_| ())
            .map_err(storage)
    }

    /// Third-party site: validated like any other address the agent could open (https only,
    /// no credentials, not financial), stored, and its host allowed with the level chosen (L17).
    pub fn add(&self, input: AddInput) -> Result<AccountView, String> {
        let settings = self.settings.get();
        let name = input.name.trim().to_string();
        let n = name.chars().count();
        if !(1..=60).contains(&n) {
            return Err("El nombre debe tener entre 1 y 60 caracteres.".into());
        }
        let raw = input.url.trim();
        if raw.chars().count() > MAX_URL {
            return Err(format!(
                "La dirección es demasiado larga (máximo {MAX_URL} caracteres)."
            ));
        }
        let mut url = Url::parse(raw).map_err(|_| "La dirección no es válida.".to_string())?;
        if url.scheme() != "https" {
            return Err("La dirección debe empezar por https://.".into());
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err("La dirección no puede incluir usuario ni contraseña.".into());
        }
        let host = url
            .host_str()
            .unwrap_or("")
            .trim_end_matches('.')
            .to_lowercase();
        if !is_valid_domain(&host) {
            return Err(
                "La dirección debe tener un dominio válido (ej.: https://miempresa.com/).".into(),
            );
        }
        url.set_fragment(None);
        let url = url.to_string();
        if is_financial_url_with(&url, &settings.blocked_domains) {
            return Err(PURCHASE_MESSAGE.into());
        }
        let existing = self.accounts()?;
        let key = name.to_lowercase();
        if existing.iter().any(|a| a.name.to_lowercase() == key) {
            return Err("Ya existe una cuenta con ese nombre.".into());
        }
        if existing.iter().any(|a| a.host == host) {
            return Err(format!("Ya existe una cuenta para ese sitio ({host})."));
        }
        let row = AccountRow {
            id: uuid::Uuid::new_v4().to_string(),
            name,
            url,
            host: host.clone(),
            read_only: input.read_only,
            created_at: now_iso(),
        };
        self.repo.insert(&row).map_err(storage)?;
        if let Err(e) = self.set_domain(&host, input.read_only) {
            let _ = self.repo.delete(&row.id); // one step: no account without its domain
            return Err(e);
        }
        self.view_of(&row.id)
    }

    /// Removes a third-party site; optionally also its allowed-domain entry.
    pub fn remove(&self, id: &str, remove_domain: bool) -> Result<(), String> {
        let a = self.resolve(id)?;
        if a.builtin_flag() {
            return Err("Los servicios integrados no se pueden quitar.".into());
        }
        if remove_domain {
            self.remove_domain(&a.host)?;
        }
        self.repo.delete(&a.id).map_err(storage)?;
        self.opened
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|x| x != &a.id);
        Ok(())
    }

    /// "Permitir que Farrx use <servicio>": adds the domain to the allowed list. WhatsApp Web is
    /// always read-only whatever `read_only` says.
    pub fn allow_domain(&self, id: &str, read_only: bool) -> Result<AccountView, String> {
        let a = self.resolve(id)?;
        let read_only = read_only || a.kind == Kind::Whatsapp;
        self.set_domain(&a.host, read_only)?;
        self.view_of(&a.id)
    }

    fn check_not_financial(&self, a: &Account) -> Result<(), String> {
        if is_financial_url_with(&a.url, &self.settings.get().blocked_domains) {
            return Err(PURCHASE_MESSAGE.into());
        }
        Ok(())
    }

    /// Opens plain Edge (no automation) on the dedicated profile directly at the service URL, so
    /// the user lands in the service after signing in (and not on a generic sign-in page).
    pub async fn open_login(&self, id: &str) -> Result<(), String> {
        let a = self.resolve(id)?;
        self.check_not_financial(&a)?;
        self.browser
            .open_login(Some(a.url.clone()))
            .await
            .map_err(|e| e.to_string())?;
        let mut o = self.opened.lock().unwrap_or_else(|e| e.into_inner());
        if !o.contains(&a.id) {
            o.push(a.id);
        }
        Ok(())
    }

    /// Waits until the login window is closed and returns the services opened in it (each one
    /// is reported once) so the screen can verify them. Empty when nothing was opened or another
    /// watcher is already waiting.
    pub async fn watch_login(&self) -> Vec<String> {
        {
            let mut w = self.watching.lock().unwrap_or_else(|e| e.into_inner());
            if *w {
                return vec![];
            }
            *w = true;
        }
        while self.browser.login_open() {
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        *self.watching.lock().unwrap_or_else(|e| e.into_inner()) = false;
        std::mem::take(&mut *self.opened.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// "Verificar": is the dedicated profile signed in to this service? Refuses while the login
    /// window is open or a task may be using the browser. Stores and returns the result.
    pub async fn verify(&self, id: &str, task_running: bool) -> Result<AccountView, String> {
        let a = self.resolve(id)?;
        self.check_not_financial(&a)?;
        if self.browser.login_open() {
            return Err(BrowserError::LoginOpen.to_string());
        }
        if task_running {
            return Err(TASK_RUNNING_MESSAGE.into());
        }
        let (status, detail) = match self
            .browser
            .probe_session(&a.url, a.kind.probe_kind())
            .await
        {
            Ok(v) => status_from_probe(&v),
            Err(e @ (BrowserError::LoginOpen | BrowserError::InUse | BrowserError::Cancelled)) => {
                return Err(e.to_string())
            }
            Err(e) => (
                "error",
                Some(e.to_string().chars().take(MAX_DETAIL).collect()),
            ),
        };
        self.repo
            .set_status(&a.id, status, detail.as_deref(), &now_iso())
            .map_err(storage)?;
        self.view_of(&a.id)
    }
}
