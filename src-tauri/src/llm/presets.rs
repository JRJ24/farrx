//! The providers Farrx knows (S28) and the rules for custom base URLs.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Native Anthropic Messages API.
    Anthropic,
    /// OpenAI Chat Completions (also Gemini, OpenRouter, Groq, Mistral, DeepSeek, xAI, Ollama, LM Studio).
    OpenAiCompat,
}

#[derive(Debug)]
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub kind: Kind,
    /// Empty for Anthropic (fixed endpoint) and Personalizado (the user's URL).
    pub base_url: &'static str,
    pub needs_key: bool,
    /// Runs on this PC: nothing leaves it and it costs nothing.
    pub local: bool,
    /// Where to get a key (or install the runtime).
    pub docs_url: &'static str,
    pub suggested_model: &'static str,
    /// OpenAI wants `max_completion_tokens`; the rest of the compatible APIs `max_tokens`.
    pub max_tokens_field: &'static str,
    /// Mistral only accepts 9-character alphanumeric tool call ids.
    pub short_ids: bool,
}

const fn compat(
    id: &'static str,
    name: &'static str,
    base_url: &'static str,
    docs_url: &'static str,
    suggested_model: &'static str,
) -> Preset {
    Preset {
        id,
        name,
        kind: Kind::OpenAiCompat,
        base_url,
        needs_key: true,
        local: false,
        docs_url,
        suggested_model,
        max_tokens_field: "max_tokens",
        short_ids: false,
    }
}

/// Endpoints checked against each provider's official documentation on 2026-12-31:
/// platform.openai.com/docs/api-reference/chat, ai.google.dev/gemini-api/docs/openai,
/// openrouter.ai/docs/api-reference/overview, console.groq.com/docs/openai,
/// docs.mistral.ai/api, api-docs.deepseek.com, docs.x.ai/docs/api-reference,
/// docs.ollama.com/api/openai-compatibility, lmstudio.ai/docs/developer/openai-compat.
pub const PRESETS: &[Preset] = &[
    Preset {
        id: "anthropic",
        name: "Anthropic",
        kind: Kind::Anthropic,
        base_url: "",
        needs_key: true,
        local: false,
        docs_url: "https://console.anthropic.com/settings/keys",
        suggested_model: "claude-sonnet-5-6",
        max_tokens_field: "max_tokens",
        short_ids: false,
    },
    Preset {
        max_tokens_field: "max_completion_tokens",
        ..compat(
            "openai",
            "OpenAI",
            "https://api.openai.com/v1",
            "https://platform.openai.com/api-keys",
            "gpt-4.1",
        )
    },
    compat(
        "gemini",
        "Google Gemini",
        "https://generativelanguage.googleapis.com/v1beta/openai",
        "https://aistudio.google.com/apikey",
        "gemini-3-flash-preview",
    ),
    compat(
        "openrouter",
        "OpenRouter",
        "https://openrouter.ai/api/v1",
        "https://openrouter.ai/keys",
        "",
    ),
    compat(
        "groq",
        "Groq",
        "https://api.groq.com/openai/v1",
        "https://console.groq.com/keys",
        "",
    ),
    Preset {
        short_ids: true,
        ..compat(
            "mistral",
            "Mistral",
            "https://api.mistral.ai/v1",
            "https://console.mistral.ai/api-keys",
            "",
        )
    },
    compat(
        "deepseek",
        "DeepSeek",
        "https://api.deepseek.com",
        "https://platform.deepseek.com/api_keys",
        "deepseek-flash",
    ),
    Preset {
        max_tokens_field: "max_completion_tokens",
        ..compat(
            "xai",
            "xAI",
            "https://api.grok.com/v1",
            "https://console.x.ai",
            "grok-4.7",
        )
    },
    Preset {
        needs_key: false,
        local: true,
        ..compat(
            "ollama",
            "Ollama",
            "http://localhost:11434/v1",
            "https://ollama.com/download",
            "",
        )
    },
    Preset {
        needs_key: false,
        local: true,
        ..compat(
            "lmstudio",
            "LM Studio",
            "http://localhost:1234/v1",
            "https://lmstudio.ai/docs/developer/openai-compat",
            "",
        )
    },
    Preset {
        needs_key: false,
        ..compat("custom", "Personalizado", "", "", "")
    },
];

pub fn preset(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

fn host_is_local(host: &str) -> bool {
    host == "localhost" || host == "127.0.0.1"
}

/// True for `http(s)://localhost` and `127.0.0.1`: the request stays on this PC.
pub fn is_local_url(url: &str) -> bool {
    reqwest::Url::parse(url.trim())
        .ok()
        .and_then(|u| u.host_str().map(host_is_local))
        .unwrap_or(false)
}

/// Rules for a custom base URL: https only (plain http just for localhost / 127.0.0.1),
/// no credentials, no query or fragment. Returns the URL without a trailing slash.
pub fn validate_base_url(url: &str) -> Result<String, String> {
    let raw = url.trim();
    if raw.is_empty() {
        return Err("Indica la URL base del proveedor (ej.: https://api.ejemplo.com/v1).".into());
    }
    let u = reqwest::Url::parse(raw)
        .map_err(|_| "La URL base no es válida (ej.: https://api.ejemplo.com/v1).".to_string())?;
    if !u.username().is_empty() || u.password().is_some() {
        return Err(
            "La URL base no puede incluir usuario ni contraseña; usa el campo de clave.".into(),
        );
    }
    if u.query().is_some() || u.fragment().is_some() {
        return Err("La URL base no puede incluir parámetros (?) ni fragmentos (#).".into());
    }
    let host = u.host_str().ok_or("La URL base no es válida.")?;
    match u.scheme() {
        "https" => {}
        "http" if host_is_local(host) => {}
        _ => {
            return Err(
                "La URL base debe usar https (http solo se admite para localhost o 127.0.0.1)."
                    .into(),
            )
        }
    }
    Ok(raw.trim_end_matches('/').to_string())
}

/// What the UI needs to show a preset.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PresetView {
    pub id: &'static str,
    pub name: &'static str,
    pub base_url: &'static str,
    pub needs_key: bool,
    pub local: bool,
    pub docs_url: &'static str,
    pub suggested_model: &'static str,
}

pub fn views() -> Vec<PresetView> {
    PRESETS
        .iter()
        .map(|p| PresetView {
            id: p.id,
            name: p.name,
            base_url: p.base_url,
            needs_key: p.needs_key,
            local: p.local,
            docs_url: p.docs_url,
            suggested_model: p.suggested_model,
        })
        .collect()
}
