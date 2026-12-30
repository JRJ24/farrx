import { describe, expect, it } from 'vitest';
import {
  CONSENT_TEXT,
  MAX_RECORD_SECONDS,
  bytesToBase64,
  dictationReducer,
  encodeWav,
  formatMb,
  formatTimer,
  initialDictation,
  micErrorMessage,
  progressPercent,
  recordingToWavBase64,
  resample,
  type DictationState,
} from '../../src/lib/voice';

const ascii = (b: Uint8Array, from: number, to: number) => String.fromCharCode(...b.subarray(from, to));

describe('encodeWav', () => {
  it('writes a 16-bit mono PCM header with the right fields', () => {
    const wav = encodeWav(new Float32Array([0, 0.5, -0.5, 0]), 16_000);
    const v = new DataView(wav.buffer);
    expect(wav.length).toBe(44 + 8);
    expect(ascii(wav, 0, 4)).toBe('RIFF');
    expect(v.getUint32(4, true)).toBe(36 + 8);
    expect(ascii(wav, 8, 16)).toBe('WAVEfmt ');
    expect(v.getUint32(16, true)).toBe(16);
    expect(v.getUint16(20, true)).toBe(1);
    expect(v.getUint16(22, true)).toBe(1);
    expect(v.getUint32(24, true)).toBe(16_000);
    expect(v.getUint32(28, true)).toBe(32_000);
    expect(v.getUint16(32, true)).toBe(2);
    expect(v.getUint16(34, true)).toBe(16);
    expect(ascii(wav, 36, 40)).toBe('data');
    expect(v.getUint32(40, true)).toBe(8);
  });

  it('converts and clips samples', () => {
    const wav = encodeWav(new Float32Array([1, -1, 2, -3, 0.5, Number.NaN]), 8000);
    const v = new DataView(wav.buffer);
    const s = (i: number) => v.getInt16(44 + i * 2, true);
    expect(s(0)).toBe(32767);
    expect(s(1)).toBe(-32768);
    expect(s(2)).toBe(32767);
    expect(s(3)).toBe(-32768);
    expect(s(4)).toBe(16384);
    expect(s(5)).toBe(0);
    expect(new DataView(wav.buffer).getUint32(24, true)).toBe(8000);
  });

  it('handles empty audio (header only)', () => {
    const wav = encodeWav(new Float32Array(0), 16_000);
    expect(wav.length).toBe(44);
    expect(new DataView(wav.buffer).getUint32(40, true)).toBe(0);
  });
});

describe('resample / base64', () => {
  it('keeps the array when the rate matches and scales the length otherwise', () => {
    const a = new Float32Array(480).fill(0.25);
    expect(resample(a, 16_000, 16_000)).toBe(a);
    expect(resample(a, 48_000, 16_000).length).toBe(160);
    expect(resample(new Float32Array(441), 44_100, 16_000).length).toBe(160);
    expect(resample(new Float32Array([0, 1]), 8000, 16_000)[1]).toBeCloseTo(0.5);
  });
  it('encodes base64 across chunk boundaries', () => {
    const big = new Uint8Array(100_000).map((_, i) => i % 251);
    const back = Uint8Array.from(atob(bytesToBase64(big)), (c) => c.charCodeAt(0));
    expect(back).toEqual(big);
  });
  it('produces a 16 kHz WAV (<4 MB for 60 s) from a 48 kHz recording', () => {
    const wav = Uint8Array.from(atob(recordingToWavBase64(new Float32Array(48_000 * 60), 48_000)), (c) => c.charCodeAt(0));
    expect(new DataView(wav.buffer).getUint32(24, true)).toBe(16_000);
    expect(wav.length).toBe(44 + 16_000 * 60 * 2);
    expect(wav.length).toBeLessThan(4 * 1024 * 1024);
  });
});

describe('formatting and messages', () => {
  it('formats timer, sizes and percentages', () => {
    expect(formatTimer(0)).toBe('0:00');
    expect(formatTimer(7.9)).toBe('0:07');
    expect(formatTimer(60)).toBe('1:00');
    expect(formatMb(76_400_000)).toBe('76 MB');
    expect(progressPercent(50, 200)).toBe(25);
    expect(progressPercent(5, 0)).toBe(0);
    expect(progressPercent(300, 200)).toBe(100);
  });
  it('explains microphone errors in Spanish', () => {
    expect(micErrorMessage({ name: 'NotAllowedError' })).toContain('permiso denegado');
    expect(micErrorMessage({ name: 'NotFoundError' })).toBe('No se encontró ningún micrófono.');
    expect(micErrorMessage({ name: 'NotReadableError' })).toContain('otra aplicación');
    expect(micErrorMessage(new Error('x'))).toBe('No se pudo iniciar la grabación.');
  });
  it('has the consent text of the spec', () => {
    expect(CONSENT_TEXT).toBe(
      'Para dictar, Farrx descarga un modelo de voz (≈76 MB) desde Hugging Face. El audio se procesa solo en tu PC y nunca se envía a internet.',
    );
  });
});

describe('dictationReducer', () => {
  const run = (actions: Parameters<typeof dictationReducer>[1][], from: DictationState = initialDictation) =>
    actions.reduce(dictationReducer, from);

  it('walks consent -> download -> ready', () => {
    let s = run([{ type: 'need-consent' }]);
    expect(s.phase).toBe('consent');
    s = run([{ type: 'download-started', total: 100 }, { type: 'progress', received: 40, total: 100 }], s);
    expect(s).toMatchObject({ phase: 'downloading', progress: { received: 40, total: 100 } });
    s = run([{ type: 'download-finished' }], s);
    expect(s.phase).toBe('idle');
    expect(s.notice).toContain('Modelo de voz listo');
  });
  it('declining consent or cancelling returns to idle without error', () => {
    expect(run([{ type: 'need-consent' }, { type: 'consent-declined' }])).toEqual(initialDictation);
    expect(run([{ type: 'download-started', total: 1 }, { type: 'cancelled' }])).toEqual(initialDictation);
  });
  it('ignores late progress after the download ended', () => {
    const s = run([{ type: 'download-started', total: 10 }, { type: 'cancelled' }, { type: 'progress', received: 5, total: 10 }]);
    expect(s).toEqual(initialDictation);
  });
  it('records, caps the timer at 60 s, transcribes and finishes', () => {
    let s = run([{ type: 'recording-started' }, { type: 'tick', elapsed: 12.3 }]);
    expect(s).toMatchObject({ phase: 'recording', elapsed: 12.3 });
    s = run([{ type: 'tick', elapsed: 75 }], s);
    expect(s.elapsed).toBe(MAX_RECORD_SECONDS);
    s = run([{ type: 'transcribing' }, { type: 'tick', elapsed: 3 }], s);
    expect(s.phase).toBe('transcribing');
    expect(s.elapsed).toBe(MAX_RECORD_SECONDS);
    expect(run([{ type: 'done' }], s)).toEqual(initialDictation);
  });
  it('failures reset to idle with the message', () => {
    expect(run([{ type: 'recording-started' }, { type: 'failed', message: 'No se encontró ningún micrófono.' }])).toEqual({
      ...initialDictation,
      error: 'No se encontró ningún micrófono.',
    });
  });
});
