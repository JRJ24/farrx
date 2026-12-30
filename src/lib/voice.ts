/** Pure helpers of voice dictation (S25): WAV encoding, resampling, state machine, messages. */

export const MAX_RECORD_SECONDS = 60;
/** Shortest recording worth transcribing. */
export const MIN_RECORD_SECONDS = 0.4;
/** Whisper's sample rate; sending it already resampled keeps a 60 s WAV under 2 MB. */
export const WHISPER_RATE = 16_000;

export const CONSENT_TEXT =
  'Para dictar, Farrx descarga un modelo de voz (≈76 MB) desde Hugging Face. El audio se procesa solo en tu PC y nunca se envía a internet.';

/** Linear resampling of mono samples. Returns the same array when the rates match. */
export function resample(samples: Float32Array, from: number, to: number): Float32Array {
  if (from === to || samples.length === 0) return samples;
  const length = Math.max(1, Math.round((samples.length * to) / from));
  const out = new Float32Array(length);
  const ratio = from / to;
  for (let i = 0; i < length; i++) {
    const pos = i * ratio;
    const i0 = Math.min(Math.floor(pos), samples.length - 1);
    const i1 = Math.min(i0 + 1, samples.length - 1);
    const frac = pos - i0;
    out[i] = (samples[i0] ?? 0) * (1 - frac) + (samples[i1] ?? 0) * frac;
  }
  return out;
}

/** 16-bit PCM mono WAV (44-byte header). Samples outside [-1, 1] are clipped; NaN becomes silence. */
export function encodeWav(samples: Float32Array, sampleRate: number): Uint8Array {
  const dataLen = samples.length * 2;
  const bytes = new Uint8Array(44 + dataLen);
  const view = new DataView(bytes.buffer);
  const tag = (offset: number, text: string) => {
    for (let i = 0; i < text.length; i++) view.setUint8(offset + i, text.charCodeAt(i));
  };
  tag(0, 'RIFF');
  view.setUint32(4, 36 + dataLen, true);
  tag(8, 'WAVE');
  tag(12, 'fmt ');
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true); // PCM
  view.setUint16(22, 1, true); // mono
  view.setUint32(24, sampleRate, true);
  view.setUint32(28, sampleRate * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  tag(36, 'data');
  view.setUint32(40, dataLen, true);
  for (let i = 0; i < samples.length; i++) {
    const s = samples[i] ?? 0;
    const c = Number.isNaN(s) ? 0 : Math.max(-1, Math.min(1, s));
    view.setInt16(44 + i * 2, c < 0 ? Math.round(c * 0x8000) : Math.round(c * 0x7fff), true);
  }
  return bytes;
}

export function bytesToBase64(bytes: Uint8Array): string {
  let bin = '';
  for (let i = 0; i < bytes.length; i += 0x8000) {
    bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  }
  return btoa(bin);
}

/** Recorded audio (any rate) to the base64 WAV that `voice_transcribe` takes. */
export function recordingToWavBase64(samples: Float32Array, sampleRate: number): string {
  return bytesToBase64(encodeWav(resample(samples, sampleRate, WHISPER_RATE), WHISPER_RATE));
}

/** `m:ss` */
export function formatTimer(seconds: number): string {
  const s = Math.max(0, Math.floor(seconds));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
}

export function formatMb(bytes: number): string {
  return `${Math.round(bytes / 1_000_000)} MB`;
}

export function progressPercent(received: number, total: number): number {
  if (total <= 0) return 0;
  return Math.max(0, Math.min(100, Math.round((received / total) * 100)));
}

/** Spanish message for a getUserMedia / recording failure. */
export function micErrorMessage(e: unknown): string {
  const name = typeof e === 'object' && e !== null && 'name' in e ? String((e as { name: unknown }).name) : '';
  switch (name) {
    case 'NotAllowedError':
    case 'SecurityError':
      return 'No se pudo usar el micrófono: permiso denegado. Actívalo en Configuración de Windows › Privacidad › Micrófono.';
    case 'NotFoundError':
    case 'OverconstrainedError':
      return 'No se encontró ningún micrófono.';
    case 'NotReadableError':
    case 'AbortError':
      return 'El micrófono no está disponible (¿lo usa otra aplicación?).';
    default:
      return 'No se pudo iniciar la grabación.';
  }
}

export type DictationPhase = 'idle' | 'consent' | 'downloading' | 'recording' | 'transcribing';

export interface DictationState {
  phase: DictationPhase;
  /** Seconds recorded. */
  elapsed: number;
  progress: { received: number; total: number } | null;
  error: string | null;
  notice: string | null;
}

export const initialDictation: DictationState = { phase: 'idle', elapsed: 0, progress: null, error: null, notice: null };

export type DictationAction =
  | { type: 'need-consent' }
  | { type: 'consent-declined' }
  | { type: 'download-started'; total: number }
  | { type: 'progress'; received: number; total: number }
  | { type: 'download-finished' }
  | { type: 'recording-started' }
  | { type: 'tick'; elapsed: number }
  | { type: 'transcribing' }
  | { type: 'done' }
  | { type: 'cancelled' }
  | { type: 'failed'; message: string };

export function dictationReducer(s: DictationState, a: DictationAction): DictationState {
  switch (a.type) {
    case 'need-consent':
      return { ...initialDictation, phase: 'consent' };
    case 'consent-declined':
    case 'cancelled':
    case 'done':
      return { ...initialDictation };
    case 'download-started':
      return { ...initialDictation, phase: 'downloading', progress: { received: 0, total: a.total } };
    case 'progress':
      // Late events never reopen a finished or cancelled download.
      return s.phase === 'downloading' ? { ...s, progress: { received: a.received, total: a.total } } : s;
    case 'download-finished':
      return { ...initialDictation, notice: 'Modelo de voz listo. Pulsa el micrófono para dictar.' };
    case 'recording-started':
      return { ...initialDictation, phase: 'recording' };
    case 'tick':
      return s.phase === 'recording' ? { ...s, elapsed: Math.min(a.elapsed, MAX_RECORD_SECONDS) } : s;
    case 'transcribing':
      return { ...s, phase: 'transcribing', error: null, notice: null };
    case 'failed':
      return { ...initialDictation, error: a.message };
  }
}
