import { describe, expect, it } from 'vitest';
import { formatEgress } from '../../src/lib/format';
import {
  PRICE_UNKNOWN_NOTICE,
  buildModelPrices,
  isLocalProvider,
  keyIsMissing,
  modelNames,
  parsePrice,
  priceNotice,
  providerChangePatch,
  providerName,
  testLines,
  validateBaseUrl,
  visionLabel,
} from '../../src/lib/providers';
import { defaultSettings } from '../../src/shared/defaults';
import type { LlmKeysStatus, ModelView, ProviderPreset } from '../../src/shared/types';

const presets: ProviderPreset[] = [
  { id: 'anthropic', name: 'Anthropic', baseUrl: '', needsKey: true, local: false, docsUrl: 'https://console.anthropic.com/settings/keys', suggestedModel: 'claude-sonnet-5-6' },
  { id: 'openai', name: 'OpenAI', baseUrl: 'https://api.openai.com/v1', needsKey: true, local: false, docsUrl: 'https://platform.openai.com/api-keys', suggestedModel: 'gpt-4.1' },
  { id: 'ollama', name: 'Ollama', baseUrl: 'http://localhost:11434/v1', needsKey: false, local: true, docsUrl: 'https://ollama.com/download', suggestedModel: '' },
  { id: 'custom', name: 'Personalizado', baseUrl: '', needsKey: false, local: false, docsUrl: '', suggestedModel: '' },
];

describe('provider names', () => {
  it('knows the presets and falls back to the id', () => {
    expect(providerName('openai')).toBe('OpenAI');
    expect(providerName('gemini')).toBe('Google Gemini');
    expect(providerName('custom')).toBe('Personalizado');
    expect(providerName('otro')).toBe('otro');
    expect(isLocalProvider('ollama')).toBe(true);
    expect(isLocalProvider('lmstudio')).toBe(true);
    expect(isLocalProvider('openai')).toBe(false);
  });
});

describe('egress notice shows the real provider and model (S11)', () => {
  it('names a remote provider', () => {
    expect(formatEgress({ provider: 'openai', model: 'gpt-4.1', textBytes: 2048, imageCount: 2 })).toBe(
      'Enviado a OpenAI (gpt-4.1): 2,0 KB de texto, 2 imágenes',
    );
    expect(formatEgress({ provider: 'anthropic', model: 'claude-sonnet-5-6', textBytes: 20480, imageCount: 1 })).toBe(
      'Enviado a Anthropic (claude-sonnet-5-6): 20 KB de texto, 1 imagen',
    );
  });
  it('says when it stays on this PC', () => {
    expect(formatEgress({ provider: 'ollama', model: 'llama3.2', textBytes: 1024, imageCount: 0 })).toBe(
      'Procesado en tu PC con Ollama (llama3.2): 1,0 KB de texto, 0 imágenes',
    );
  });
});

describe('missing key banner', () => {
  const none: LlmKeysStatus = { encryptionAvailable: true, configured: { anthropic: false, openai: true, custom: false } };
  it('warns for hosted providers without a key', () => {
    expect(keyIsMissing('anthropic', presets, none)).toBe(true);
    expect(keyIsMissing('openai', presets, none)).toBe(false);
  });
  it('never warns for local or key-optional providers, nor while loading', () => {
    expect(keyIsMissing('ollama', presets, none)).toBe(false);
    expect(keyIsMissing('custom', presets, none)).toBe(false);
    expect(keyIsMissing('anthropic', presets, null)).toBe(false);
    expect(keyIsMissing('anthropic', [], none)).toBe(false);
  });
});

describe('price helpers', () => {
  it('parses a non-negative decimal (comma or dot)', () => {
    expect(parsePrice('2.5')).toBe(2.5);
    expect(parsePrice(' 0,75 ')).toBe(0.75);
    expect(parsePrice('0')).toBe(0);
    for (const bad of ['', 'abc', '-1', '1e9x', 'Infinity']) expect(parsePrice(bad)).toBeNull();
  });
  it('shows the conservative-price notice only for unknown prices', () => {
    expect(PRICE_UNKNOWN_NOTICE).toBe('precio desconocido: se usa un precio conservador para el límite de gasto');
    expect(priceNotice({ inputPerMTok: 15, outputPerMTok: 75, source: 'default' })).toBe(PRICE_UNKNOWN_NOTICE);
    for (const source of ['override', 'live', 'table', 'local'] as const) {
      expect(priceNotice({ inputPerMTok: 1, outputPerMTok: 1, source })).toBeNull();
    }
    expect(priceNotice(null)).toBeNull();
  });
  it('sets, replaces and removes the price of the selected model only', () => {
    const base = { 'a-model': { inputPerMTok: 1, outputPerMTok: 2 } };
    expect(buildModelPrices(base, 'b-model', '3', '4')).toEqual({ prices: { ...base, 'b-model': { inputPerMTok: 3, outputPerMTok: 4 } } });
    expect(buildModelPrices(base, 'a-model', '5,5', '6')).toEqual({ prices: { 'a-model': { inputPerMTok: 5.5, outputPerMTok: 6 } } });
    expect(buildModelPrices(base, 'a-model', '', ' ')).toEqual({ prices: {} });
    expect(buildModelPrices(base, 'b-model', '', '')).toEqual({ prices: base });
    expect(buildModelPrices(base, 'b-model', '3', '').error).toMatch(/precio/i);
    expect(buildModelPrices(base, 'b-model', '-3', '1').error).toMatch(/precio/i);
    // The input object is not mutated.
    expect(base).toEqual({ 'a-model': { inputPerMTok: 1, outputPerMTok: 2 } });
  });
});

describe('provider change and base URL', () => {
  it('switching provider resets the model to the preset suggestion and the URL', () => {
    const s = { ...defaultSettings(), provider: 'anthropic', model: 'claude-sonnet-5-6' };
    expect(providerChangePatch(s, 'openai', presets)).toEqual({ provider: 'openai', model: 'gpt-4.1', baseUrl: '' });
    expect(providerChangePatch(s, 'ollama', presets)).toEqual({ provider: 'ollama', model: '', baseUrl: '' });
    expect(providerChangePatch(s, 'anthropic', presets)).toEqual({ provider: 'anthropic', model: 'claude-sonnet-5-6', baseUrl: '' });
  });
  it('applies the same URL rules as Rust: https, or http only on localhost', () => {
    expect(validateBaseUrl('https://api.ejemplo.com/v1')).toBeNull();
    expect(validateBaseUrl('http://localhost:11434/v1')).toBeNull();
    expect(validateBaseUrl('http://127.0.0.1:1234')).toBeNull();
    for (const bad of ['', 'api.ejemplo.com', 'http://api.ejemplo.com/v1', 'https://user:pw@api.ejemplo.com', 'https://a.com/v1?key=1', 'http://localhost.evil.com']) {
      expect(validateBaseUrl(bad), bad).not.toBeNull();
    }
  });
});

describe('model list and test result', () => {
  const models: ModelView[] = [
    { id: 'b', name: null, vision: null, price: { inputPerMTok: 1, outputPerMTok: 2, source: 'table' } },
    { id: 'a', name: 'A', vision: true, price: { inputPerMTok: 1, outputPerMTok: 2, source: 'table' } },
  ];
  it('lists the ids for the selector', () => expect(modelNames(models)).toEqual(['b', 'a']));
  it('labels image support, including unknown', () => {
    expect(visionLabel(true)).toBe('Acepta imágenes');
    expect(visionLabel(false)).toBe('No acepta imágenes (Farrx no le enviará capturas de pantalla)');
    expect(visionLabel(null)).toBe('Imágenes: no se pudo determinar');
  });
  it('summarizes a connection test', () => {
    expect(testLines({ toolCalling: true, vision: true, message: 'ok', price: { inputPerMTok: 1, outputPerMTok: 1, source: 'table' } })).toEqual([
      'Herramientas: funcionan',
      'Acepta imágenes',
    ]);
    const lines = testLines({ toolCalling: false, vision: null, message: 'no llamó', price: { inputPerMTok: 15, outputPerMTok: 75, source: 'default' } });
    expect(lines[0]).toBe('Herramientas: el modelo no llamó a la herramienta de prueba');
    expect(lines).toContain('Imágenes: no se pudo determinar');
    expect(lines).toContain(PRICE_UNKNOWN_NOTICE);
  });
});
