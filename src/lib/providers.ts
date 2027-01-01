import type { LlmKeysStatus, LlmTestResult, ModelPrice, ModelView, PriceView, ProviderPreset, Settings } from '../shared/types';

/** Names for egress notices (S11); the full list with URLs comes from `llm_providers`. */
const NAMES: Record<string, string> = {
  anthropic: 'Anthropic',
  openai: 'OpenAI',
  gemini: 'Google Gemini',
  openrouter: 'OpenRouter',
  groq: 'Groq',
  mistral: 'Mistral',
  deepseek: 'DeepSeek',
  xai: 'xAI',
  ollama: 'Ollama',
  lmstudio: 'LM Studio',
  custom: 'Personalizado',
};

const LOCAL = new Set(['ollama', 'lmstudio']);

export const PRICE_UNKNOWN_NOTICE = 'precio desconocido: se usa un precio conservador para el límite de gasto';

export function providerName(id: string): string {
  return NAMES[id] ?? id;
}

/** Ollama and LM Studio run on this PC: nothing is sent out. */
export function isLocalProvider(id: string): boolean {
  return LOCAL.has(id);
}

/** True when the selected provider needs a key and none is saved. Unknown state never warns. */
export function keyIsMissing(provider: string, presets: ProviderPreset[], keys: LlmKeysStatus | null): boolean {
  const preset = presets.find((p) => p.id === provider);
  if (!preset || !keys || !preset.needsKey) return false;
  return keys.configured[provider] !== true;
}

/** A non-negative decimal; accepts a comma. `null` when it is not a valid price. */
export function parsePrice(input: string): number | null {
  const t = input.trim().replace(',', '.');
  if (!/^\d+(\.\d+)?$/.test(t)) return null;
  const n = Number(t);
  return Number.isFinite(n) ? n : null;
}

export function priceNotice(price: PriceView | null): string | null {
  return price?.source === 'default' ? PRICE_UNKNOWN_NOTICE : null;
}

/** Applies the price fields to the saved map: both empty removes this model's price. */
export function buildModelPrices(
  current: Record<string, ModelPrice>,
  model: string,
  inputText: string,
  outputText: string,
): { prices: Record<string, ModelPrice>; error?: undefined } | { prices?: undefined; error: string } {
  const next = { ...current };
  const blank = inputText.trim() === '' && outputText.trim() === '';
  if (blank) {
    delete next[model];
    return { prices: next };
  }
  const input = parsePrice(inputText);
  const output = parsePrice(outputText);
  if (input === null || output === null) {
    return { error: 'El precio del modelo necesita entrada y salida: números de 0 o más (US$ por millón de tokens).' };
  }
  next[model] = { inputPerMTok: input, outputPerMTok: output };
  return { prices: next };
}

/** Settings to send when the user picks another provider: its suggested model, no custom URL. */
export function providerChangePatch(
  settings: Settings,
  providerId: string,
  presets: ProviderPreset[],
): Pick<Settings, 'provider' | 'model' | 'baseUrl'> {
  const preset = presets.find((p) => p.id === providerId);
  const keep = providerId === settings.provider;
  return {
    provider: providerId,
    model: keep ? settings.model : (preset?.suggestedModel ?? ''),
    baseUrl: '',
  };
}

/** Same rules as the Rust side (which is the one that enforces them). `null` = valid. */
export function validateBaseUrl(raw: string): string | null {
  const url = raw.trim();
  if (!url) return 'Indica la URL base del proveedor (ej.: https://api.ejemplo.com/v1).';
  let u: URL;
  try {
    u = new URL(url);
  } catch {
    return 'La URL base no es válida (ej.: https://api.ejemplo.com/v1).';
  }
  if (u.username || u.password) return 'La URL base no puede incluir usuario ni contraseña.';
  if (u.search || u.hash) return 'La URL base no puede incluir parámetros (?) ni fragmentos (#).';
  const local = u.hostname === 'localhost' || u.hostname === '127.0.0.1';
  if (u.protocol === 'https:' || (u.protocol === 'http:' && local)) return null;
  return 'La URL base debe usar https (http solo se admite para localhost o 127.0.0.1).';
}

export function modelNames(models: ModelView[]): string[] {
  return models.map((m) => m.id);
}

export function visionLabel(vision: boolean | null): string {
  if (vision === true) return 'Acepta imágenes';
  if (vision === false) return 'No acepta imágenes (Farrx no le enviará capturas de pantalla)';
  return 'Imágenes: no se pudo determinar';
}

/** What to show after "Probar conexión". */
export function testLines(r: LlmTestResult): string[] {
  const lines = [
    r.toolCalling ? 'Herramientas: funcionan' : 'Herramientas: el modelo no llamó a la herramienta de prueba',
    visionLabel(r.vision),
  ];
  const notice = priceNotice(r.price);
  if (notice) lines.push(notice);
  return lines;
}
