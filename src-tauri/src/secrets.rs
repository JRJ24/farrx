//! API key storage (S9). The key is encrypted with the OS (Windows DPAPI, current user)
//! and kept in the app data dir. It is NEVER returned to the UI: only a status is.

use std::fs;
use std::path::PathBuf;

use crate::llm::presets::{preset, Preset};
use crate::types::{LlmKeysStatus, SecretsStatus};

const FILE_NAME: &str = "api-key.bin";
/// Binds the blob to this app: another program using DPAPI cannot decrypt it casually.
const ENTROPY: &[u8] = b"farrx-api-key-v1";

pub struct SecretStore {
    dir: PathBuf,
}

impl SecretStore {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn file(&self) -> PathBuf {
        self.dir.join(FILE_NAME)
    }

    pub fn encryption_available() -> bool {
        dpapi::AVAILABLE
    }

    pub fn status(&self) -> SecretsStatus {
        SecretsStatus {
            api_key_configured: self.file().is_file(),
            encryption_available: Self::encryption_available(),
        }
    }

    pub fn set_api_key(&self, key: &str) -> Result<(), String> {
        if !Self::encryption_available() {
            return Err(
                "El cifrado del sistema no está disponible: no se guardará la clave.".into(),
            );
        }
        let blob = dpapi::protect(key.as_bytes(), ENTROPY)?;
        fs::create_dir_all(&self.dir)
            .map_err(|e| format!("No se pudo crear la carpeta de datos: {e}"))?;
        // Write to a temp file and rename so a crash never leaves a half-written key.
        let tmp = self.dir.join(format!("{FILE_NAME}.tmp"));
        fs::write(&tmp, blob).map_err(|e| format!("No se pudo guardar la clave: {e}"))?;
        fs::rename(&tmp, self.file()).map_err(|e| format!("No se pudo guardar la clave: {e}"))
    }

    pub fn clear_api_key(&self) -> Result<(), String> {
        match fs::remove_file(self.file()) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("No se pudo borrar la clave: {e}")),
        }
    }

    fn named_file(&self, name: &str) -> Result<PathBuf, String> {
        let valid = !name.is_empty()
            && name.len() <= 160
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
        if !valid {
            return Err("Nombre de secreto no válido.".into());
        }
        Ok(self.dir.join(format!("secret-{name}.bin")))
    }

    fn named_entropy(name: &str) -> Vec<u8> {
        format!("farrx-named-secret-v1:{name}").into_bytes()
    }

    /// Named secrets (connector API keys and env values). Same DPAPI protection as the
    /// model key, bound to the secret name. Never returned to the UI.
    pub fn set_named(&self, name: &str, value: &str) -> Result<(), String> {
        let file = self.named_file(name)?;
        if !Self::encryption_available() {
            return Err(
                "El cifrado del sistema no está disponible: no se guardará el secreto.".into(),
            );
        }
        let blob = dpapi::protect(value.as_bytes(), &Self::named_entropy(name))?;
        fs::create_dir_all(&self.dir)
            .map_err(|e| format!("No se pudo crear la carpeta de datos: {e}"))?;
        let tmp = file.with_extension("bin.tmp");
        fs::write(&tmp, blob).map_err(|e| format!("No se pudo guardar el secreto: {e}"))?;
        fs::rename(&tmp, file).map_err(|e| format!("No se pudo guardar el secreto: {e}"))
    }

    pub fn has_named(&self, name: &str) -> bool {
        self.named_file(name).is_ok_and(|f| f.is_file())
    }

    pub fn clear_named(&self, name: &str) -> Result<(), String> {
        match fs::remove_file(self.named_file(name)?) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(format!("No se pudo borrar el secreto: {e}")),
        }
    }

    /// Internal use only (connector launch). Never expose through a command.
    pub fn get_named(&self, name: &str) -> Option<String> {
        let blob = fs::read(self.named_file(name).ok()?).ok()?;
        let plain = dpapi::unprotect(&blob, &Self::named_entropy(name)).ok()?;
        String::from_utf8(plain).ok()
    }

    // ----------------------------------------------------- AI provider keys (S28, S9)

    fn key_preset(provider: &str) -> Result<&'static Preset, String> {
        let p = preset(provider).ok_or("Proveedor de IA no válido.")?;
        if !p.needs_key && p.id != "custom" {
            return Err(format!("{} no usa clave de API.", p.name));
        }
        Ok(p)
    }

    /// Anthropic keeps using the original key file (so keys saved before v0.2 keep working);
    /// every other provider has its own named secret.
    fn llm_secret_name(provider: &str) -> String {
        format!("llm.{provider}.apiKey")
    }

    pub fn set_llm_key(&self, provider: &str, key: &str) -> Result<(), String> {
        Self::key_preset(provider)?;
        if provider == "anthropic" {
            self.set_api_key(key)
        } else {
            self.set_named(&Self::llm_secret_name(provider), key)
        }
    }

    pub fn clear_llm_key(&self, provider: &str) -> Result<(), String> {
        Self::key_preset(provider)?;
        if provider == "anthropic" {
            self.clear_api_key()
        } else {
            self.clear_named(&Self::llm_secret_name(provider))
        }
    }

    pub fn has_llm_key(&self, provider: &str) -> bool {
        if provider == "anthropic" {
            self.file().is_file()
        } else {
            self.has_named(&Self::llm_secret_name(provider))
        }
    }

    /// Internal use only (the LLM provider). Never expose through a command.
    pub fn llm_key(&self, provider: &str) -> Option<String> {
        if provider == "anthropic" {
            self.api_key()
        } else {
            self.get_named(&Self::llm_secret_name(provider))
        }
    }

    /// Which providers have a key. Never contains the keys themselves.
    pub fn llm_keys_status(&self) -> LlmKeysStatus {
        LlmKeysStatus {
            encryption_available: Self::encryption_available(),
            configured: crate::llm::presets::PRESETS
                .iter()
                .filter(|p| p.needs_key || p.id == "custom")
                .map(|p| (p.id.to_string(), self.has_llm_key(p.id)))
                .collect(),
        }
    }

    /// Internal use only (the LLM provider). Never expose through a command.
    pub fn api_key(&self) -> Option<String> {
        let blob = fs::read(self.file()).ok()?;
        let plain = dpapi::unprotect(&blob, ENTROPY).ok()?;
        String::from_utf8(plain).ok()
    }
}

#[cfg(windows)]
mod dpapi {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    pub const AVAILABLE: bool = true;

    fn blob(data: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: data.len() as u32,
            pbData: data.as_ptr() as *mut u8,
        }
    }

    /// Copies and frees the buffer DPAPI allocated.
    fn take(out: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        if out.pbData.is_null() {
            return Vec::new();
        }
        // SAFETY: DPAPI returns `cbData` valid bytes at `pbData`, allocated with LocalAlloc.
        let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize) }.to_vec();
        // SAFETY: the buffer is owned by us now and freed exactly once.
        unsafe {
            let _ = LocalFree(Some(HLOCAL(out.pbData as *mut core::ffi::c_void)));
        }
        v
    }

    pub fn protect(data: &[u8], entropy: &[u8]) -> Result<Vec<u8>, String> {
        let input = blob(data);
        let ent = blob(entropy);
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: all pointers reference live stack values/slices for the duration of the call.
        unsafe {
            CryptProtectData(
                &input,
                PCWSTR::null(),
                Some(&ent),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
        .map_err(|e| format!("No se pudo cifrar la clave con Windows: {e}"))?;
        Ok(take(out))
    }

    pub fn unprotect(data: &[u8], entropy: &[u8]) -> Result<Vec<u8>, String> {
        let input = blob(data);
        let ent = blob(entropy);
        let mut out = CRYPT_INTEGER_BLOB::default();
        // SAFETY: as in `protect`.
        unsafe {
            CryptUnprotectData(
                &input,
                None,
                Some(&ent),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
        .map_err(|e| format!("No se pudo descifrar la clave: {e}"))?;
        Ok(take(out))
    }
}

#[cfg(not(windows))]
mod dpapi {
    pub const AVAILABLE: bool = false;

    pub fn protect(_: &[u8], _: &[u8]) -> Result<Vec<u8>, String> {
        Err("El cifrado del sistema solo está disponible en Windows.".into())
    }

    pub fn unprotect(_: &[u8], _: &[u8]) -> Result<Vec<u8>, String> {
        Err("El cifrado del sistema solo está disponible en Windows.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> PathBuf {
        let d = std::env::temp_dir().join(format!("farrx-secrets-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn status_reports_not_configured_initially() {
        let dir = temp_dir();
        let s = SecretStore::new(dir.clone()).status();
        assert!(!s.api_key_configured);
        assert_eq!(s.encryption_available, cfg!(windows));
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(windows)]
    #[test]
    fn stores_the_key_encrypted_and_reads_it_back() {
        let dir = temp_dir();
        let store = SecretStore::new(dir.clone());
        let key = "sk-ant-api03-ABCDEFGHIJKLMNOPQRSTUVWXYZ";
        store.set_api_key(key).unwrap();
        assert!(store.status().api_key_configured);
        let raw = fs::read(dir.join(FILE_NAME)).unwrap();
        assert!(
            !String::from_utf8_lossy(&raw).contains("ABCDEFGHIJKLMNOP"),
            "key must not be stored in plain text"
        );
        assert_eq!(store.api_key().as_deref(), Some(key));
        store.clear_api_key().unwrap();
        assert!(!store.status().api_key_configured);
        assert_eq!(store.api_key(), None);
        store.clear_api_key().unwrap();
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(not(windows))]
    #[test]
    fn refuses_to_store_without_os_encryption() {
        let dir = temp_dir();
        let store = SecretStore::new(dir.clone());
        assert!(store
            .set_api_key("sk-ant-api03-ABCDEFGHIJKLMNOPQRSTUVWXYZ")
            .is_err());
        assert!(!store.status().api_key_configured);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn named_secret_names_are_validated() {
        let dir = temp_dir();
        let store = SecretStore::new(dir.clone());
        for bad in ["", "../x", "a/b", "a b", "a\\b", &"x".repeat(161)] {
            assert!(store.set_named(bad, "v").is_err(), "{bad}");
            assert!(!store.has_named(bad));
            assert_eq!(store.get_named(bad), None);
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(windows)]
    #[test]
    fn named_secrets_are_encrypted_independent_and_clearable() {
        let dir = temp_dir();
        let store = SecretStore::new(dir.clone());
        store
            .set_named("connector.a.apiKey", "tok-AAAAAAAAAAAAAAAA")
            .unwrap();
        store
            .set_named("connector.b.apiKey", "tok-BBBBBBBBBBBBBBBB")
            .unwrap();
        let raw = fs::read(dir.join("secret-connector.a.apiKey.bin")).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("AAAAAAAA"));
        assert_eq!(
            store.get_named("connector.a.apiKey").as_deref(),
            Some("tok-AAAAAAAAAAAAAAAA")
        );
        assert!(store.has_named("connector.b.apiKey"));
        // The model key is a different secret.
        assert!(!store.status().api_key_configured);
        store.clear_named("connector.a.apiKey").unwrap();
        store.clear_named("connector.a.apiKey").unwrap();
        assert_eq!(store.get_named("connector.a.apiKey"), None);
        assert!(store.has_named("connector.b.apiKey"));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn llm_keys_are_only_for_providers_that_use_one() {
        let dir = temp_dir();
        let store = SecretStore::new(dir.clone());
        for bad in ["", "nope", "ollama", "lmstudio", "../x"] {
            assert!(
                store.set_llm_key(bad, "sk-test-0123456789").is_err(),
                "{bad}"
            );
            assert!(store.clear_llm_key(bad).is_err(), "{bad}");
            assert!(!store.has_llm_key(bad));
            assert_eq!(store.llm_key(bad), None);
        }
        let st = store.llm_keys_status();
        assert_eq!(st.encryption_available, cfg!(windows));
        let ids: Vec<&str> = st.configured.keys().map(String::as_str).collect();
        assert!(ids.contains(&"openai") && ids.contains(&"custom") && ids.contains(&"anthropic"));
        assert!(!ids.contains(&"ollama") && !ids.contains(&"lmstudio"));
        assert!(st.configured.values().all(|v| !v));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        let _ = fs::remove_dir_all(dir);
    }

    #[cfg(windows)]
    #[test]
    fn each_provider_has_its_own_encrypted_key_and_anthropic_reuses_the_legacy_file() {
        let dir = temp_dir();
        let store = SecretStore::new(dir.clone());
        // A key saved by an earlier version keeps working for Anthropic.
        store.set_api_key("sk-ant-legacy-AAAAAAAAAAAAAAAA").unwrap();
        assert!(store.has_llm_key("anthropic"));
        assert_eq!(
            store.llm_key("anthropic").as_deref(),
            Some("sk-ant-legacy-AAAAAAAAAAAAAAAA")
        );
        store
            .set_llm_key("openai", "sk-oai-BBBBBBBBBBBBBBBB")
            .unwrap();
        store
            .set_llm_key("gemini", "AIza-CCCCCCCCCCCCCCCC")
            .unwrap();
        assert_eq!(
            store.llm_key("openai").as_deref(),
            Some("sk-oai-BBBBBBBBBBBBBBBB")
        );
        assert_eq!(
            store.llm_key("gemini").as_deref(),
            Some("AIza-CCCCCCCCCCCCCCCC")
        );
        assert_eq!(store.llm_key("groq"), None);
        for f in fs::read_dir(&dir).unwrap() {
            let raw = fs::read(f.unwrap().path()).unwrap();
            let t = String::from_utf8_lossy(&raw);
            assert!(!t.contains("BBBBBBBB") && !t.contains("CCCCCCCC") && !t.contains("AAAAAAAA"));
        }
        let st = store.llm_keys_status();
        assert!(st.configured["openai"]);
        assert!(st.configured["anthropic"]);
        assert!(!st.configured["groq"]);
        assert!(!serde_json::to_string(&st).unwrap().contains("BBBBBBBB"));
        store.clear_llm_key("openai").unwrap();
        store.clear_llm_key("openai").unwrap();
        assert!(!store.has_llm_key("openai"));
        assert!(store.has_llm_key("gemini"));
        store.clear_llm_key("anthropic").unwrap();
        assert!(!store.status().api_key_configured);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn corrupt_blob_yields_no_key() {
        let dir = temp_dir();
        fs::write(dir.join(FILE_NAME), b"not a dpapi blob").unwrap();
        assert_eq!(SecretStore::new(dir.clone()).api_key(), None);
        let _ = fs::remove_dir_all(dir);
    }
}
