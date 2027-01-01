import { describe, expect, it } from 'vitest';
import { errorMessage } from '../../src/lib/errors';
import { formatEgress, formatKb } from '../../src/lib/format';
import { resolveDark } from '../../src/lib/theme';
import { diffSettings, normalizeDomain } from '../../src/lib/validation';
import { defaultSettings } from '../../src/shared/defaults';

describe('errorMessage', () => {
  it('passes Rust strings through', () => expect(errorMessage('Ruta no permitida')).toBe('Ruta no permitida'));
  it('uses Error messages', () => expect(errorMessage(new Error('Falló'))).toBe('Falló'));
  it('falls back in Spanish', () => {
    expect(errorMessage(undefined)).toBe('Ocurrió un error inesperado.');
    expect(errorMessage(new TypeError('x is undefined'))).toBe('No se pudo comunicar con el núcleo de Farrx.');
  });
});

describe('normalizeDomain', () => {
  it('accepts and lowercases valid hosts', () => {
    expect(normalizeDomain(' Mail.Google.com ')).toBe('mail.google.com');
    expect(normalizeDomain('web.whatsapp.com')).toBe('web.whatsapp.com');
  });
  it('rejects invalid input', () => {
    for (const bad of ['', 'localhost', '-a.com', 'https://a.com', 'a.com/x', 'a b.com', 'a..com']) {
      expect(normalizeDomain(bad)).toBeNull();
    }
  });
});

describe('diffSettings', () => {
  it('returns only changed keys', () => {
    const a = defaultSettings();
    expect(diffSettings(a, { ...a })).toEqual({});
    const b = { ...a, maxSteps: 10, allowedDomains: [{ domain: 'a.com', readOnly: true }] };
    expect(diffSettings(a, b)).toEqual({ maxSteps: 10, allowedDomains: [{ domain: 'a.com', readOnly: true }] });
  });
  it('detects nested shortcut changes', () => {
    const a = defaultSettings();
    const b = { ...a, shortcuts: { ...a.shortcuts, stopAll: 'F9' } };
    expect(Object.keys(diffSettings(a, b))).toEqual(['shortcuts']);
  });
});

describe('format and theme', () => {
  it('formats egress notice', () => {
    const e = { provider: 'anthropic', model: 'claude-sonnet-5-6' };
    expect(formatEgress({ ...e, textBytes: 2048, imageCount: 2 })).toBe('Enviado a Anthropic (claude-sonnet-5-6): 2,0 KB de texto, 2 imágenes');
    expect(formatEgress({ ...e, textBytes: 20480, imageCount: 1 })).toBe('Enviado a Anthropic (claude-sonnet-5-6): 20 KB de texto, 1 imagen');
    expect(formatKb(0)).toBe('0,0');
  });
  it('resolves dark mode', () => {
    expect(resolveDark('dark', false)).toBe(true);
    expect(resolveDark('light', true)).toBe(false);
    expect(resolveDark('system', true)).toBe(true);
    expect(resolveDark('system', false)).toBe(false);
  });
});

describe('blocked domains setting', () => {
  it('defaults to empty and is part of the settings diff', () => {
    const a = defaultSettings();
    expect(a.blockedDomains).toEqual([]);
    expect(diffSettings(a, { ...a, blockedDomains: ['tienda.example.com'] })).toEqual({
      blockedDomains: ['tienda.example.com'],
    });
  });
});
