import { useCallback, useEffect, useReducer, useRef, useState } from 'react';
import type { VoiceProgress, VoiceStatus } from '../shared/types';
import { call, onVoiceProgress, onVoiceToggle } from './api';
import {
  MAX_RECORD_SECONDS,
  MIN_RECORD_SECONDS,
  dictationReducer,
  initialDictation,
  micErrorMessage,
  recordingToWavBase64,
} from './voice';

const CANCELLED_DOWNLOAD = 'cancel';
const CANCELLED_TRANSCRIPTION = 'Transcripción cancelada.';

interface Recorder {
  /** Stops and returns what was recorded. */
  stop: () => { samples: Float32Array; sampleRate: number };
  /** Stops and drops the audio. */
  discard: () => void;
}

/** Microphone through getUserMedia + Web Audio. The audio never leaves memory except to the local worker. */
async function startRecorder(): Promise<Recorder> {
  const stream = await navigator.mediaDevices.getUserMedia({
    audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true },
  });
  const ctx = new AudioContext();
  const source = ctx.createMediaStreamSource(stream);
  // ScriptProcessor keeps the strict CSP (no blob/worklet script needed).
  const node = ctx.createScriptProcessor(4096, 1, 1);
  const chunks: Float32Array[] = [];
  let length = 0;
  const limit = ctx.sampleRate * MAX_RECORD_SECONDS;
  node.onaudioprocess = (e) => {
    if (length >= limit) return;
    const data = e.inputBuffer.getChannelData(0);
    const take = Math.min(data.length, limit - length);
    chunks.push(data.slice(0, take));
    length += take;
  };
  source.connect(node);
  node.connect(ctx.destination);
  const sampleRate = ctx.sampleRate;
  const release = () => {
    node.onaudioprocess = null;
    node.disconnect();
    source.disconnect();
    stream.getTracks().forEach((t) => t.stop());
    void ctx.close();
  };
  return {
    stop: () => {
      release();
      const samples = new Float32Array(length);
      let at = 0;
      for (const c of chunks) {
        samples.set(c, at);
        at += c.length;
      }
      return { samples, sampleRate };
    },
    discard: release,
  };
}

/** Model status and download/delete. The consent dialog is the caller's job. */
export function useVoiceModel() {
  const [status, setStatus] = useState<VoiceStatus | null>(null);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      const s = await call('voice_status');
      setStatus(s);
      return s;
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      return null;
    }
  }, []);

  useEffect(() => {
    void refresh();
    let off: (() => void) | undefined;
    let alive = true;
    onVoiceProgress((p: VoiceProgress) =>
      setStatus((s) => (s ? { ...s, model: { state: 'downloading', received: p.received, total: p.total } } : s)),
    ).then(
      (u) => (alive ? (off = u) : u()),
      () => undefined,
    );
    return () => {
      alive = false;
      off?.();
    };
  }, [refresh]);

  /** Only after explicit consent. */
  const download = useCallback(async () => {
    setError(null);
    try {
      await call('voice_download_model');
    } catch (e) {
      const m = e instanceof Error ? e.message : String(e);
      if (!m.toLowerCase().includes(CANCELLED_DOWNLOAD)) setError(m);
    }
    return refresh();
  }, [refresh]);

  const cancel = useCallback(async () => {
    try {
      await call('voice_cancel_download');
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }, []);

  const remove = useCallback(async () => {
    setError(null);
    try {
      await call('voice_delete_model');
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
    return refresh();
  }, [refresh]);

  return { status, error, refresh, download, cancel, remove };
}

/**
 * Dictation: mic button / shortcut -> (consent + download if needed) -> record (max 60 s)
 * -> local transcription -> `onText` (the caller puts it in the input, or sends it when
 * the user enabled auto-send).
 */
export function useDictation(onText: (text: string) => void, onShortcut?: () => void) {
  const [state, dispatch] = useReducer(dictationReducer, initialDictation);
  const phase = useRef(state.phase);
  phase.current = state.phase;
  const recorder = useRef<Recorder | null>(null);
  const timer = useRef<ReturnType<typeof setInterval> | null>(null);
  const startedAt = useRef(0);
  const downloadCancelled = useRef(false);
  const textRef = useRef(onText);
  textRef.current = onText;
  const finishRef = useRef<() => void>(() => undefined);

  const clearTimer = () => {
    if (timer.current) clearInterval(timer.current);
    timer.current = null;
  };

  const transcribe = useCallback(async (audio: { samples: Float32Array; sampleRate: number }) => {
    if (audio.samples.length / audio.sampleRate < MIN_RECORD_SECONDS) {
      dispatch({ type: 'failed', message: 'La grabación es demasiado corta. Mantén el micrófono un poco más.' });
      return;
    }
    dispatch({ type: 'transcribing' });
    try {
      const text = await call('voice_transcribe', { audio: recordingToWavBase64(audio.samples, audio.sampleRate) });
      if (text.trim() === '') {
        dispatch({ type: 'failed', message: 'No se entendió nada. Inténtalo de nuevo.' });
        return;
      }
      dispatch({ type: 'done' });
      textRef.current(text.trim());
    } catch (e) {
      const m = e instanceof Error ? e.message : String(e);
      // Stop button: a cancelled transcription is not an error.
      dispatch(m === CANCELLED_TRANSCRIPTION ? { type: 'cancelled' } : { type: 'failed', message: m });
    }
  }, []);

  const finishRecording = useCallback(() => {
    const r = recorder.current;
    if (!r) return;
    recorder.current = null;
    clearTimer();
    void transcribe(r.stop());
  }, [transcribe]);
  finishRef.current = finishRecording;

  const startRecording = useCallback(async () => {
    try {
      const r = await startRecorder();
      recorder.current = r;
      startedAt.current = Date.now();
      dispatch({ type: 'recording-started' });
      timer.current = setInterval(() => {
        const elapsed = (Date.now() - startedAt.current) / 1000;
        dispatch({ type: 'tick', elapsed });
        if (elapsed >= MAX_RECORD_SECONDS) finishRef.current();
      }, 250);
    } catch (e) {
      dispatch({ type: 'failed', message: micErrorMessage(e) });
    }
  }, []);

  /** Mic button and shortcut. */
  const toggle = useCallback(async () => {
    switch (phase.current) {
      case 'recording':
        finishRecording();
        return;
      case 'idle': {
        let s: VoiceStatus;
        try {
          s = await call('voice_status');
        } catch (e) {
          dispatch({ type: 'failed', message: e instanceof Error ? e.message : String(e) });
          return;
        }
        if (s.model.state === 'ready') await startRecording();
        else if (s.model.state === 'downloading') dispatch({ type: 'download-started', total: s.model.total });
        else dispatch({ type: 'need-consent' });
        return;
      }
      default:
        return;
    }
  }, [finishRecording, startRecording]);

  /** "Descargar" in the consent dialog. */
  const acceptDownload = useCallback(async () => {
    downloadCancelled.current = false;
    dispatch({ type: 'download-started', total: 0 });
    try {
      await call('voice_download_model');
      dispatch({ type: 'download-finished' });
    } catch (e) {
      const m = e instanceof Error ? e.message : String(e);
      dispatch(downloadCancelled.current ? { type: 'cancelled' } : { type: 'failed', message: m });
    }
  }, []);

  /** "Cancelar" in the consent dialog or on the progress bar. */
  const cancelDownload = useCallback(async () => {
    if (phase.current === 'downloading') {
      downloadCancelled.current = true;
      try {
        await call('voice_cancel_download');
      } catch {
        /* the download promise reports the outcome */
      }
    } else {
      dispatch({ type: 'consent-declined' });
    }
  }, []);

  /** Drops a recording without transcribing it. */
  const discardRecording = useCallback(() => {
    recorder.current?.discard();
    recorder.current = null;
    clearTimer();
    dispatch({ type: 'cancelled' });
  }, []);

  useEffect(() => {
    let off: (() => void) | undefined;
    let alive = true;
    onVoiceProgress((p) => dispatch({ type: 'progress', received: p.received, total: p.total })).then(
      (u) => (alive ? (off = u) : u()),
      () => undefined,
    );
    return () => {
      alive = false;
      off?.();
    };
  }, []);

  const shortcutRef = useRef(onShortcut);
  shortcutRef.current = onShortcut;
  const toggleRef = useRef(toggle);
  toggleRef.current = toggle;
  useEffect(() => {
    let off: (() => void) | undefined;
    let alive = true;
    onVoiceToggle(() => {
      shortcutRef.current?.();
      void toggleRef.current();
    }).then(
      (u) => (alive ? (off = u) : u()),
      () => undefined,
    );
    return () => {
      alive = false;
      off?.();
    };
  }, []);

  // Leaving the screen never leaves the microphone open.
  useEffect(
    () => () => {
      recorder.current?.discard();
      clearTimer();
    },
    [],
  );

  return { state, toggle, acceptDownload, cancelDownload, discardRecording };
}
