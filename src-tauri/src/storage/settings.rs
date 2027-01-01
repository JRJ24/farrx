use regex::Regex;
use rusqlite::{params, OptionalExtension};
use serde::Deserialize;
use serde_json::Value;
use std::sync::OnceLock;

use super::{Db, StorageError};
use crate::llm::presets::{preset, validate_base_url};
use crate::llm::pricing::Price;
use crate::types::{AllowedDomain, ModifyMode, Settings, Shortcuts, ThemeMode};

const KEY: &str = "settings";

pub const DEFAULT_MODEL: &str = "claude-sonnet-5-6";
pub const DEFAULT_PROVIDER: &str = "anthropic";
pub const DEFAULT_VOICE_SHORTCUT: &str = "Control+Alt+V";

/// Defaults are restrictive: nothing is allowed until the user adds it.
pub fn default_settings() -> Settings {
    Settings {
        provider: DEFAULT_PROVIDER.into(),
        model: DEFAULT_MODEL.into(),
        base_url: String::new(),
        model_prices: Default::default(),
        max_steps: 40,
        max_cost_usd: 1.0,
        modify_mode: ModifyMode::Confirm,
        allowed_folders: vec![],
        allowed_apps: vec![],
        allowed_domains: vec![],
        blocked_domains: vec![],
        theme: ThemeMode::System,
        confirm_screenshots: true,
        shortcuts: Shortcuts {
            toggle_window: "Control+Alt+Space".into(),
            stop_all: "Control+Alt+X".into(),
        },
        start_with_windows: true,
        voice_auto_send: false,
        voice_shortcut: DEFAULT_VOICE_SHORTCUT.into(),
    }
}

fn domain_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[a-z0-9-]+(\.[a-z0-9-]+)+$").expect("domain regex"))
}

/// True for a lowercase dotted host name like `mail.google.com` (what `allowedDomains` accepts).
pub(crate) fn is_valid_domain(d: &str) -> bool {
    !d.starts_with('-') && domain_re().is_match(d)
}

fn check_len(name: &str, v: &str, min: usize, max: usize) -> Result<(), String> {
    let n = v.chars().count();
    if n < min || n > max {
        return Err(format!(
            "«{name}» debe tener entre {min} y {max} caracteres."
        ));
    }
    Ok(())
}

impl Settings {
    /// Validates with the same limits as the Electron `settingsSchema` and
    /// returns the normalized copy (trimmed strings, lowercase domains).
    pub fn validated(mut self) -> Result<Settings, String> {
        self.model = self.model.trim().to_string();
        check_len("Modelo", &self.model, 1, 100)?;
        self.provider = self.provider.trim().to_string();
        if preset(&self.provider).is_none() {
            return Err("Proveedor de IA no válido.".into());
        }
        // The base URL only matters for Personalizado; for presets it is cleared.
        self.base_url = if self.provider == "custom" {
            validate_base_url(&self.base_url)?
        } else {
            String::new()
        };
        if self.model_prices.len() > 200 {
            return Err("Demasiados precios por modelo (máximo 200).".into());
        }
        for (name, p) in &self.model_prices {
            check_len("Modelo del precio", name, 1, 100)?;
            for v in [p.input_per_mtok, p.output_per_mtok] {
                if !v.is_finite() || !(0.0..=100_000.0).contains(&v) {
                    return Err(format!(
                        "El precio de «{name}» debe estar entre 0 y 100000 US$ por millón de tokens."
                    ));
                }
            }
        }
        if !(1..=500).contains(&self.max_steps) {
            return Err("El máximo de pasos debe estar entre 1 y 500.".into());
        }
        if !self.max_cost_usd.is_finite() || !(0.01..=100.0).contains(&self.max_cost_usd) {
            return Err("El gasto máximo debe estar entre 0,01 y 100 US$.".into());
        }
        if self.allowed_folders.len() > 100 {
            return Err("Demasiadas carpetas permitidas (máximo 100).".into());
        }
        for f in &mut self.allowed_folders {
            *f = f.trim().to_string();
            check_len("Carpeta permitida", f, 3, 1000)?;
        }
        if self.allowed_apps.len() > 200 {
            return Err("Demasiadas aplicaciones permitidas (máximo 200).".into());
        }
        for a in &mut self.allowed_apps {
            *a = a.trim().to_string();
            check_len("Aplicación permitida", a, 1, 200)?;
        }
        if self.allowed_domains.len() > 200 {
            return Err("Demasiados dominios permitidos (máximo 200).".into());
        }
        for d in &mut self.allowed_domains {
            d.domain = d.domain.trim().to_lowercase();
            check_len("Dominio", &d.domain, 1, 253)?;
            if d.domain.starts_with('-') || !domain_re().is_match(&d.domain) {
                return Err(format!(
                    "Dominio inválido (ej.: mail.google.com): «{}».",
                    d.domain
                ));
            }
        }
        if self.blocked_domains.len() > 200 {
            return Err("Demasiados dominios bloqueados (máximo 200).".into());
        }
        for d in &mut self.blocked_domains {
            *d = d.trim().to_lowercase();
            check_len("Dominio bloqueado", d, 1, 253)?;
            if d.starts_with('-') || !domain_re().is_match(d) {
                return Err(format!(
                    "Dominio bloqueado inválido (ej.: tienda.example.com): «{d}»."
                ));
            }
        }
        self.shortcuts.toggle_window = self.shortcuts.toggle_window.trim().to_string();
        self.shortcuts.stop_all = self.shortcuts.stop_all.trim().to_string();
        check_len("Atajo de ventana", &self.shortcuts.toggle_window, 1, 60)?;
        check_len("Atajo de parada", &self.shortcuts.stop_all, 1, 60)?;
        self.voice_shortcut = self.voice_shortcut.trim().to_string();
        check_len("Atajo de voz", &self.voice_shortcut, 1, 60)?;
        Ok(self)
    }
}

/// Partial update. Unknown keys are rejected.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsPatch {
    pub provider: Option<String>,
    pub model: Option<String>,
    pub base_url: Option<String>,
    pub model_prices: Option<std::collections::BTreeMap<String, Price>>,
    pub max_steps: Option<i64>,
    pub max_cost_usd: Option<f64>,
    pub modify_mode: Option<ModifyMode>,
    pub allowed_folders: Option<Vec<String>>,
    pub allowed_apps: Option<Vec<String>>,
    pub allowed_domains: Option<Vec<AllowedDomain>>,
    pub blocked_domains: Option<Vec<String>>,
    pub theme: Option<ThemeMode>,
    pub confirm_screenshots: Option<bool>,
    pub shortcuts: Option<Shortcuts>,
    pub start_with_windows: Option<bool>,
    pub voice_auto_send: Option<bool>,
    pub voice_shortcut: Option<String>,
}

impl SettingsPatch {
    pub fn from_value(v: Value) -> Result<Self, String> {
        serde_json::from_value(v).map_err(|_| {
            "Ajustes no válidos: hay un campo desconocido o con un tipo incorrecto.".to_string()
        })
    }

    fn apply(self, mut s: Settings) -> Settings {
        if let Some(v) = self.provider {
            s.provider = v;
        }
        if let Some(v) = self.model {
            s.model = v;
        }
        if let Some(v) = self.base_url {
            s.base_url = v;
        }
        if let Some(v) = self.model_prices {
            s.model_prices = v;
        }
        if let Some(v) = self.max_steps {
            s.max_steps = v;
        }
        if let Some(v) = self.max_cost_usd {
            s.max_cost_usd = v;
        }
        if let Some(v) = self.modify_mode {
            s.modify_mode = v;
        }
        if let Some(v) = self.allowed_folders {
            s.allowed_folders = v;
        }
        if let Some(v) = self.allowed_apps {
            s.allowed_apps = v;
        }
        if let Some(v) = self.allowed_domains {
            s.allowed_domains = v;
        }
        if let Some(v) = self.blocked_domains {
            s.blocked_domains = v;
        }
        if let Some(v) = self.theme {
            s.theme = v;
        }
        if let Some(v) = self.confirm_screenshots {
            s.confirm_screenshots = v;
        }
        if let Some(v) = self.shortcuts {
            s.shortcuts = v;
        }
        if let Some(v) = self.start_with_windows {
            s.start_with_windows = v;
        }
        if let Some(v) = self.voice_auto_send {
            s.voice_auto_send = v;
        }
        if let Some(v) = self.voice_shortcut {
            s.voice_shortcut = v;
        }
        s
    }
}

/// Settings are stored as one validated JSON document. Invalid stored data falls back to defaults.
#[derive(Clone)]
pub struct SettingsRepo {
    db: Db,
}

impl SettingsRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub fn get(&self) -> Settings {
        let raw: Option<String> = self
            .db
            .conn()
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![KEY],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();
        let Some(raw) = raw else {
            return default_settings();
        };
        let Ok(Value::Object(stored)) = serde_json::from_str::<Value>(&raw) else {
            return default_settings();
        };
        let mut merged = serde_json::to_value(default_settings()).expect("settings serialize");
        if let Value::Object(map) = &mut merged {
            for (k, v) in stored {
                map.insert(k, v);
            }
        }
        serde_json::from_value::<Settings>(merged)
            .ok()
            .and_then(|s| s.validated().ok())
            .unwrap_or_else(default_settings)
    }

    /// Validates the merged result before saving; an invalid patch changes nothing.
    pub fn update(&self, patch: Value) -> Result<Settings, StorageError> {
        let patch = SettingsPatch::from_value(patch).map_err(StorageError::Invalid)?;
        let merged = patch
            .apply(self.get())
            .validated()
            .map_err(StorageError::Invalid)?;
        let json =
            serde_json::to_string(&merged).map_err(|e| StorageError::Invalid(e.to_string()))?;
        self.db.conn().execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![KEY, json],
        )?;
        Ok(merged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::open_memory;
    use serde_json::json;

    #[test]
    fn returns_restrictive_defaults_on_first_run() {
        let repo = SettingsRepo::new(open_memory().unwrap());
        assert_eq!(repo.get(), default_settings());
        assert!(repo.get().allowed_folders.is_empty());
        assert_eq!(repo.get().modify_mode, ModifyMode::Confirm);
    }

    #[test]
    fn persists_a_valid_patch() {
        let repo = SettingsRepo::new(open_memory().unwrap());
        repo.update(json!({"maxSteps": 10, "allowedFolders": ["C:\\Users\\me\\Downloads"]}))
            .unwrap();
        assert_eq!(repo.get().max_steps, 10);
        assert_eq!(repo.get().allowed_folders, ["C:\\Users\\me\\Downloads"]);
    }

    #[test]
    fn voice_settings_default_off_and_ctrl_alt_v_and_validate() {
        let repo = SettingsRepo::new(open_memory().unwrap());
        assert!(!repo.get().voice_auto_send);
        assert_eq!(repo.get().voice_shortcut, "Control+Alt+V");
        let s = repo
            .update(json!({"voiceAutoSend": true, "voiceShortcut": " Control+Alt+D "}))
            .unwrap();
        assert!(s.voice_auto_send);
        assert_eq!(s.voice_shortcut, "Control+Alt+D");
        assert_eq!(repo.get(), s);
        assert!(repo.update(json!({"voiceShortcut": ""})).is_err());
        assert!(repo.update(json!({"voiceAutoSend": "si"})).is_err());
        assert_eq!(repo.get(), s);
    }

    #[test]
    fn rejects_an_invalid_patch_and_leaves_stored_settings_unchanged() {
        let repo = SettingsRepo::new(open_memory().unwrap());
        repo.update(json!({"maxSteps": 10})).unwrap();
        assert!(repo.update(json!({"maxSteps": -1})).is_err());
        assert!(repo.update(json!({"unknownKey": true})).is_err());
        assert!(repo
            .update(json!({"allowedDomains": [{"domain": "not a domain", "readOnly": false}]}))
            .is_err());
        assert_eq!(repo.get().max_steps, 10);
    }

    #[test]
    fn validates_limits_and_normalizes() {
        let repo = SettingsRepo::new(open_memory().unwrap());
        assert!(repo.update(json!({"maxCostUsd": 0.0})).is_err());
        assert!(repo.update(json!({"maxCostUsd": 101})).is_err());
        assert!(repo.update(json!({"maxSteps": 501})).is_err());
        assert!(repo.update(json!({"allowedFolders": ["C:"]})).is_err());
        assert!(repo.update(json!({"model": "  "})).is_err());
        assert!(repo
            .update(json!({"allowedDomains": [{"domain": "-a.com", "readOnly": false}]}))
            .is_err());
        assert!(repo
            .update(json!({"shortcuts": {"toggleWindow": "A", "stopAll": "B", "x": "y"}}))
            .is_err());
        let s = repo
            .update(json!({"allowedDomains": [{"domain": "  Mail.Google.COM ", "readOnly": true}], "model": " m "}))
            .unwrap();
        assert_eq!(s.allowed_domains[0].domain, "mail.google.com");
        assert_eq!(s.model, "m");
        assert_eq!(repo.get(), s);
    }

    #[test]
    fn blocked_domains_are_normalized_and_persisted() {
        let repo = SettingsRepo::new(open_memory().unwrap());
        assert!(repo.get().blocked_domains.is_empty());
        let s = repo
            .update(json!({"blockedDomains": ["  Tienda.Example.COM "]}))
            .unwrap();
        assert_eq!(s.blocked_domains, ["tienda.example.com"]);
        assert_eq!(repo.get().blocked_domains, ["tienda.example.com"]);
    }

    #[test]
    fn invalid_blocked_domains_are_rejected_and_stored_data_is_unchanged() {
        let repo = SettingsRepo::new(open_memory().unwrap());
        repo.update(json!({"blockedDomains": ["uno.example"], "maxSteps": 7}))
            .unwrap();
        let before = repo.get();
        for bad in [
            json!(["not a domain"]),
            json!(["-a.com"]),
            json!(["https://a.com/x"]),
            json!([""]),
            json!(["sin-punto"]),
            json!([5]),
        ] {
            assert!(repo.update(json!({"blockedDomains": bad})).is_err());
            assert_eq!(repo.get(), before);
        }
        let many: Vec<String> = (0..201).map(|i| format!("d{i}.example")).collect();
        assert!(repo.update(json!({"blockedDomains": many})).is_err());
        // A valid field in the same patch is not applied when blockedDomains is invalid.
        assert!(repo
            .update(json!({"maxSteps": 9, "blockedDomains": ["bad domain"]}))
            .is_err());
        assert_eq!(repo.get(), before);
    }

    #[test]
    fn start_with_windows_defaults_on_and_old_stored_settings_get_the_default() {
        let db = open_memory().unwrap();
        // Settings saved before Phase 4 have no such key.
        db.conn()
            .execute(
                "INSERT INTO settings (key, value) VALUES ('settings', '{\"maxSteps\": 12}')",
                [],
            )
            .unwrap();
        let repo = SettingsRepo::new(db);
        assert!(repo.get().start_with_windows);
        assert_eq!(repo.get().max_steps, 12);
        let s = repo.update(json!({"startWithWindows": false})).unwrap();
        assert!(!s.start_with_windows);
        assert!(!repo.get().start_with_windows);
        assert!(repo.update(json!({"startWithWindows": "si"})).is_err());
        assert!(!repo.get().start_with_windows);
    }

    #[test]
    fn settings_saved_before_multi_provider_migrate_to_anthropic_keeping_the_model() {
        let db = open_memory().unwrap();
        db.conn()
            .execute(
                "INSERT INTO settings (key, value) VALUES ('settings', '{\"model\": \"claude-opus-5-6\", \"maxSteps\": 12}')",
                [],
            )
            .unwrap();
        let repo = SettingsRepo::new(db);
        let s = repo.get();
        assert_eq!(s.provider, "anthropic");
        assert_eq!(s.model, "claude-opus-5-6");
        assert_eq!(s.base_url, "");
        assert!(s.model_prices.is_empty());
        assert_eq!(s.max_steps, 12);
    }

    #[test]
    fn provider_model_base_url_and_prices_are_saved_and_validated() {
        let repo = SettingsRepo::new(open_memory().unwrap());
        let s = repo
            .update(json!({"provider": "openai", "model": "gpt-4.1", "baseUrl": "https://ignored.example/v1"}))
            .unwrap();
        // The base URL only applies to Personalizado.
        assert_eq!((s.provider.as_str(), s.base_url.as_str()), ("openai", ""));
        let s = repo
            .update(json!({"provider": "custom", "baseUrl": " https://api.example.com/v1/ ", "model": "m"}))
            .unwrap();
        assert_eq!(s.base_url, "https://api.example.com/v1");
        let s = repo
            .update(json!({"modelPrices": {"m": {"inputPerMTok": 1.5, "outputPerMTok": 6.0}}}))
            .unwrap();
        assert_eq!(s.model_prices["m"].input_per_mtok, 1.5);
        assert_eq!(repo.get(), s);
        assert!(serde_json::to_value(&s).unwrap()["modelPrices"]["m"]["outputPerMTok"] == 6.0);
    }

    #[test]
    fn invalid_provider_url_or_prices_are_rejected_and_nothing_changes() {
        let repo = SettingsRepo::new(open_memory().unwrap());
        repo.update(json!({"provider": "ollama", "model": "llama3.2"}))
            .unwrap();
        let before = repo.get();
        for bad in [
            json!({"provider": "nope"}),
            json!({"provider": "custom"}),
            json!({"provider": "custom", "baseUrl": "http://api.example.com/v1"}),
            json!({"provider": "custom", "baseUrl": "https://u:p@api.example.com/v1"}),
            json!({"modelPrices": {"m": {"inputPerMTok": -1.0, "outputPerMTok": 1.0}}}),
            json!({"modelPrices": {"m": {"inputPerMTok": 1.0}}}),
            json!({"modelPrices": {"m": {"inputPerMTok": 1.0, "outputPerMTok": 1.0, "x": 1}}}),
            json!({"modelPrices": {"": {"inputPerMTok": 1.0, "outputPerMTok": 1.0}}}),
            json!({"modelPrices": {"m": {"inputPerMTok": 1e9, "outputPerMTok": 1.0}}}),
        ] {
            assert!(repo.update(bad.clone()).is_err(), "{bad}");
            assert_eq!(repo.get(), before, "{bad}");
        }
        let many: serde_json::Map<String, Value> = (0..201)
            .map(|i| {
                (
                    format!("m{i}"),
                    json!({"inputPerMTok": 1.0, "outputPerMTok": 1.0}),
                )
            })
            .collect();
        assert!(repo.update(json!({"modelPrices": many})).is_err());
        assert_eq!(repo.get(), before);
    }

    #[test]
    fn corrupt_stored_data_falls_back_to_defaults() {
        let db = open_memory().unwrap();
        db.conn()
            .execute(
                "INSERT INTO settings (key, value) VALUES ('settings', '{\"maxSteps\": 9999}')",
                [],
            )
            .unwrap();
        assert_eq!(SettingsRepo::new(db).get(), default_settings());
    }
}
