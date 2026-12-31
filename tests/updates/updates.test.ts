import { describe, expect, it } from 'vitest';
import {
  MAX_NOTES_CHARS,
  checkMessage,
  formatNotes,
  formatUpdateDate,
  progressMessage,
  updatePercent,
} from '../../src/lib/updates';
import { COMMAND_NAMES } from '../../src/shared/commands';

describe('updatePercent', () => {
  it('is a rounded percentage capped at 100', () => {
    expect(updatePercent(50, 200)).toBe(25);
    expect(updatePercent(300, 200)).toBe(100);
    expect(updatePercent(-5, 200)).toBe(0);
  });
  it('is null when the total is unknown or invalid', () => {
    expect(updatePercent(10, null)).toBeNull();
    expect(updatePercent(10, 0)).toBeNull();
    expect(updatePercent(10, Number.NaN)).toBeNull();
  });
});

describe('messages', () => {
  it('says up to date or names the new version', () => {
    const none = { available: false, version: null, notes: null, date: null };
    expect(checkMessage(none, '0.1.0')).toBe('Farrx está al día (versión 0.1.0).');
    expect(checkMessage({ ...none, available: true, version: '0.2.0' }, '0.1.0')).toBe(
      'Hay una versión nueva: 0.2.0 (tienes la 0.1.0).',
    );
  });
  it('describes each install phase', () => {
    expect(progressMessage({ phase: 'downloading', received: 1, total: 4 })).toBe('Descargando la actualización… 25%');
    expect(progressMessage({ phase: 'downloading', received: 1, total: null })).toBe('Descargando la actualización…');
    expect(progressMessage({ phase: 'installing', received: 0, total: null })).toContain('Instalando');
    expect(progressMessage({ phase: 'done', received: 0, total: null })).toContain('reiniciará');
  });
});

describe('release notes and date', () => {
  it('drops empty notes and caps long ones', () => {
    expect(formatNotes(null)).toBeNull();
    expect(formatNotes('   ')).toBeNull();
    expect(formatNotes(' Mejoras ')).toBe('Mejoras');
    const long = formatNotes('a'.repeat(MAX_NOTES_CHARS + 50)) ?? '';
    expect(long.length).toBe(MAX_NOTES_CHARS + 1);
    expect(long.endsWith('…')).toBe(true);
  });
  it('formats ISO-like dates and keeps unknown text', () => {
    expect(formatUpdateDate('2026-01-31T10:00:00Z')).toBe('31/01/2026');
    expect(formatUpdateDate('2026-01-31 10:00:00.0 +00:00:00')).toBe('31/01/2026');
    expect(formatUpdateDate('mañana')).toBe('mañana');
    expect(formatUpdateDate(null)).toBeNull();
  });
});

describe('contract', () => {
  it('exposes the four update commands and nothing from the updater/process plugins', () => {
    for (const c of ['updates_status', 'updates_set_auto_check', 'updates_check', 'updates_install']) {
      expect(COMMAND_NAMES).toContain(c);
    }
    expect(COMMAND_NAMES.some((c) => c.startsWith('plugin:'))).toBe(false);
  });
});
