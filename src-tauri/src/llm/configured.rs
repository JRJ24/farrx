//! The provider the agent really uses (S28): picks the backend from the saved settings on every
//! call, so changing provider or model in Configuración applies to the next task without
//! restarting. It also lists models, runs the connection test and caches live OpenRouter prices.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde::Serialize;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::anthropic::{self, AnthropicProvider};
use super::capabilities::vision_support;
use super::openai::{self, build_client, ModelInfo, OpenAiConfig, OpenAiProvider};
use super::presets::{is_local_url, preset, validate_base_url, Kind, Preset};
use super::pricing::{resolve, Price, PriceSource};
use super::types::*;
use super::{LlmProvider, TextHandler};
use crate::storage::SettingsRepo;

/// Reads the saved API key of a provider id (never cached here).
pub type KeySource = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

const BACKOFF: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(3)];

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct PriceView {
    #[serde(rename = "inputPerMTok")]
    pub input_per_mtok: f64,
    #[serde(rename = "outputPerMTok")]
    pub output_per_mtok: f64,
    pub source: PriceSource,
}

impl PriceView {
    fn of((p, source): (Price, PriceSource)) -> Self {
        Self {
            input_per_mtok: p.input_per_mtok,
            output_per_mtok: p.output_per_mtok,
            source,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelView {
    pub id: String,
    pub name: Option<String>,
    /// `None` = unknown.
    pub vision: Option<bool>,
    pub price: PriceView,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestResult {
    /// The model called the dummy tool: tool calling works.
    pub tool_calling: bool,
    /// `None` = could not be determined.
    pub vision: Option<bool>,
    pub message: String,
    pub price: PriceView,
}

struct Target {
    preset: &'static Preset,
    base_url: String,
    local: bool,
}

impl Target {
    fn openai_cfg(&self) -> OpenAiConfig {
        OpenAiConfig {
            id: self.preset.id.to_string(),
            label: self.preset.name.to_string(),
            base_url: self.base_url.clone(),
            max_tokens_field: self.preset.max_tokens_field,
            short_ids: self.preset.short_ids,
            local: self.local,
            needs_key: self.preset.needs_key,
        }
    }
}

pub struct ConfiguredProvider {
    settings: SettingsRepo,
    keys: KeySource,
    client: reqwest::Client,
    anthropic_url: String,
    /// Live model data (OpenRouter prices and modalities) per (provider, model).
    live: Mutex<HashMap<(String, String), ModelInfo>>,
    live_tried: Mutex<HashSet<String>>,
    usage_flags: Mutex<HashMap<String, Arc<AtomicBool>>>,
    backoff: [Duration; 2],
}

impl ConfiguredProvider {
    pub fn new(settings: SettingsRepo, keys: KeySource) -> Self {
        Self {
            settings,
            keys,
            client: build_client(),
            anthropic_url: anthropic::API_URL.to_string(),
            live: Mutex::default(),
            live_tried: Mutex::default(),
            usage_flags: Mutex::default(),
            backoff: BACKOFF,
        }
    }

    fn target(&self, provider: &str, base_url: Option<&str>) -> Result<Target, String> {
        let preset = preset(provider).ok_or("Proveedor de IA no válido.")?;
        let base_url = match preset.kind {
            Kind::Anthropic => String::new(),
            Kind::OpenAiCompat if preset.id == "custom" => {
                let raw = match base_url {
                    Some(u) => u.to_string(),
                    None => self.settings.get().base_url,
                };
                validate_base_url(&raw)?
            }
            Kind::OpenAiCompat => preset.base_url.to_string(),
        };
        let local = preset.local || (preset.id == "custom" && is_local_url(&base_url));
        Ok(Target {
            preset,
            base_url,
            local,
        })
    }

    fn current(&self) -> Result<Target, String> {
        self.target(&self.settings.get().provider, None)
    }

    fn live_get(&self, provider: &str, model: &str) -> Option<ModelInfo> {
        self.live
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(provider.to_string(), model.to_string()))
            .cloned()
    }

    /// Remembers live data from a model listing (used for prices and image support).
    pub fn absorb_models(&self, provider: &str, models: &[ModelInfo]) {
        let mut live = self.live.lock().unwrap_or_else(|e| e.into_inner());
        for m in models {
            live.insert((provider.to_string(), m.id.clone()), m.clone());
        }
    }

    fn price_for(
        &self,
        provider: &str,
        local: bool,
        model: &str,
        user: Option<Price>,
    ) -> (Price, PriceSource) {
        let live = self.live_get(provider, model).and_then(|m| m.price);
        resolve(model, user, live, local)
    }

    fn user_price(&self, model: &str) -> Option<Price> {
        self.settings.get().model_prices.get(model).copied()
    }

    /// The price the spending limit would use for `model` on the saved provider.
    pub fn price_info(&self, model: &str) -> PriceView {
        self.price_info_for(&self.settings.get().provider, model)
    }

    pub fn price_info_for(&self, provider: &str, model: &str) -> PriceView {
        let local = self
            .target(provider, None)
            .map(|t| t.local)
            .unwrap_or(false);
        PriceView::of(self.price_for(provider, local, model, self.user_price(model)))
    }

    fn vision_for(&self, provider: &str, model: &str) -> Option<bool> {
        self.live_get(provider, model)
            .and_then(|m| m.vision)
            .or_else(|| vision_support(provider, model))
    }

    fn key(&self, provider: &str) -> Option<String> {
        (self.keys)(provider)
    }

    /// OpenRouter publishes per-token prices on its models endpoint: fetched once, best effort.
    async fn ensure_live(&self, target: &Target) {
        if target.preset.id != "openrouter" {
            return;
        }
        {
            let mut tried = self.live_tried.lock().unwrap_or_else(|e| e.into_inner());
            if !tried.insert("openrouter".into()) {
                return;
            }
        }
        let cfg = target.openai_cfg();
        let key = self.key("openrouter");
        if let Ok(models) =
            openai::list_models(&self.client, &cfg, key.as_deref(), "openrouter").await
        {
            self.absorb_models("openrouter", &models);
        }
    }

    async fn stream_target(
        &self,
        target: &Target,
        request: &LlmRequest,
        on_text: TextHandler<'_>,
        cancel: &CancellationToken,
    ) -> Result<LlmResponse, LlmError> {
        match target.preset.kind {
            Kind::Anthropic => {
                let keys = self.keys.clone();
                let p = AnthropicProvider::with_endpoint(
                    Arc::new(move || keys("anthropic")),
                    self.anthropic_url.clone(),
                    self.backoff,
                );
                p.stream(request, on_text, cancel).await
            }
            Kind::OpenAiCompat => {
                let flag = self
                    .usage_flags
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .entry(target.base_url.clone())
                    .or_insert_with(|| Arc::new(AtomicBool::new(true)))
                    .clone();
                let keys = self.keys.clone();
                let id = target.preset.id.to_string();
                let p = OpenAiProvider::with_client(
                    self.client.clone(),
                    target.openai_cfg(),
                    Arc::new(move || keys(&id)),
                    flag,
                    self.backoff,
                );
                p.stream(request, on_text, cancel).await
            }
        }
    }

    pub async fn list_models(
        &self,
        provider: &str,
        base_url: Option<&str>,
    ) -> Result<Vec<ModelView>, String> {
        let target = self.target(provider, base_url)?;
        let key = self.key(provider);
        let models = match target.preset.kind {
            Kind::Anthropic => {
                let key = key.ok_or("Falta la clave de API de Anthropic. Guárdala primero.")?;
                anthropic::list_models(&self.client, &key).await?
            }
            Kind::OpenAiCompat => {
                openai::list_models(&self.client, &target.openai_cfg(), key.as_deref(), provider)
                    .await?
            }
        };
        self.absorb_models(provider, &models);
        let mut views: Vec<ModelView> = models
            .into_iter()
            .map(|m| ModelView {
                price: PriceView::of(self.price_for(
                    provider,
                    target.local,
                    &m.id,
                    self.user_price(&m.id),
                )),
                vision: self.vision_for(provider, &m.id),
                id: m.id,
                name: m.name,
            })
            .collect();
        views.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(views)
    }

    /// A tiny request with one dummy tool: proves the key, the URL, the model and tool calling.
    pub async fn test(
        &self,
        provider: &str,
        model: &str,
        base_url: Option<&str>,
    ) -> Result<TestResult, String> {
        let model = model.trim();
        if model.is_empty() || model.chars().count() > 100 {
            return Err("Indica el nombre del modelo (hasta 100 caracteres).".into());
        }
        let target = self.target(provider, base_url)?;
        self.ensure_live(&target).await;
        let request = LlmRequest {
            model: model.to_string(),
            system: "Prueba de conexión de Farrx. Responde brevemente.".into(),
            messages: vec![LlmMessage::user_text(
                "Llama a la herramienta ping con el mensaje \"hola\".",
            )],
            tools: vec![LlmToolSpec {
                name: "ping".into(),
                description: "Herramienta de prueba: devuelve el mensaje recibido.".into(),
                input_schema: json!({
                    "type": "object",
                    "properties": {"message": {"type": "string"}},
                    "required": ["message"]
                }),
            }],
            max_tokens: 256,
        };
        let cancel = CancellationToken::new();
        let r = tokio::time::timeout(
            Duration::from_secs(120),
            self.stream_target(&target, &request, &|_| {}, &cancel),
        )
        .await
        .map_err(|_| "El modelo no respondió a tiempo.".to_string())?
        .map_err(|e| e.message)?;
        let tool_calling = r
            .content
            .iter()
            .any(|b| matches!(b, LlmContentBlock::ToolUse { name, .. } if name == "ping"));
        let message = if tool_calling {
            "Conexión correcta: el modelo llamó a la herramienta de prueba.".to_string()
        } else {
            "El modelo respondió, pero no llamó a la herramienta de prueba; puede que no maneje bien las herramientas.".to_string()
        };
        Ok(TestResult {
            tool_calling,
            vision: self.vision_for(provider, model),
            message,
            price: PriceView::of(self.price_for(
                provider,
                target.local,
                model,
                self.user_price(model),
            )),
        })
    }
}

impl LlmProvider for ConfiguredProvider {
    fn id(&self) -> &str {
        preset(&self.settings.get().provider).map_or("anthropic", |p| p.id)
    }

    fn label(&self) -> String {
        preset(&self.settings.get().provider)
            .map_or("Anthropic", |p| p.name)
            .to_string()
    }

    fn is_local(&self) -> bool {
        self.current().map(|t| t.local).unwrap_or(false)
    }

    fn price(&self, model: &str, user: Option<Price>) -> (Price, PriceSource) {
        let provider = self.settings.get().provider;
        self.price_for(&provider, self.is_local(), model, user)
    }

    fn supports_images(&self, model: &str) -> Option<bool> {
        self.vision_for(&self.settings.get().provider, model)
    }

    fn stream<'a>(
        &'a self,
        request: &'a LlmRequest,
        on_text: TextHandler<'a>,
        cancel: &'a CancellationToken,
    ) -> BoxFuture<'a, Result<LlmResponse, LlmError>> {
        Box::pin(async move {
            let target = self.current().map_err(LlmError::fatal)?;
            self.ensure_live(&target).await;
            self.stream_target(&target, request, on_text, cancel).await
        })
    }
}
