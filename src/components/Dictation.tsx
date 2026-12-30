import { useEffect, useRef } from 'react';
import { CONSENT_TEXT, formatTimer, MAX_RECORD_SECONDS, progressPercent } from '../lib/voice';
import { btnDanger, btnPrimary, btnSecondary } from './ui';

export function ProgressBar({ received, total }: { received: number; total: number }) {
  const pct = progressPercent(received, total);
  return (
    <div
      role="progressbar"
      aria-label="Descarga del modelo de voz"
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={pct}
      className="h-2 w-full overflow-hidden rounded bg-zinc-200 dark:bg-zinc-700"
    >
      <div className="h-full bg-blue-600" style={{ width: `${pct}%` }} />
    </div>
  );
}

/** Explicit consent before the model download (S25). */
export function VoiceConsentDialog({ onAccept, onDecline }: { onAccept: () => void; onDecline: () => void }) {
  const declineRef = useRef<HTMLButtonElement>(null);
  useEffect(() => declineRef.current?.focus(), []);
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4">
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="voice-consent-title"
        aria-describedby="voice-consent-text"
        onKeyDown={(e) => e.key === 'Escape' && onDecline()}
        className="w-full max-w-sm rounded-lg bg-white p-4 shadow-xl dark:bg-zinc-900"
      >
        <h2 id="voice-consent-title" className="mb-2 text-sm font-semibold">
          Descargar modelo de voz
        </h2>
        <p id="voice-consent-text" className="mb-4 text-sm">
          {CONSENT_TEXT}
        </p>
        <div className="flex justify-end gap-2">
          <button ref={declineRef} type="button" className={btnSecondary} onClick={onDecline}>
            Cancelar
          </button>
          <button type="button" className={btnPrimary} onClick={onAccept}>
            Descargar
          </button>
        </div>
      </div>
    </div>
  );
}

/** Download in progress with a cancel button. */
export function VoiceDownloadDialog({
  progress,
  onCancel,
}: {
  progress: { received: number; total: number } | null;
  onCancel: () => void;
}) {
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/50 p-4">
      <div
        role="dialog"
        aria-modal="true"
        aria-label="Descargando el modelo de voz"
        className="w-full max-w-sm rounded-lg bg-white p-4 shadow-xl dark:bg-zinc-900"
      >
        <p className="mb-2 text-sm">Descargando el modelo de voz… {progress ? `${progressPercent(progress.received, progress.total)} %` : ''}</p>
        <ProgressBar received={progress?.received ?? 0} total={progress?.total ?? 0} />
        <div className="mt-4 flex justify-end">
          <button type="button" className={btnSecondary} onClick={onCancel}>
            Cancelar descarga
          </button>
        </div>
      </div>
    </div>
  );
}

/** Timer + stop while recording; "Transcribiendo…" afterwards. */
export function RecordingBar({
  phase,
  elapsed,
  onStop,
  onDiscard,
}: {
  phase: 'recording' | 'transcribing';
  elapsed: number;
  onStop: () => void;
  onDiscard: () => void;
}) {
  if (phase === 'transcribing') {
    return (
      <p role="status" className="px-3 pb-1 text-xs text-zinc-600 dark:text-zinc-300">
        Transcribiendo…
      </p>
    );
  }
  return (
    <div role="status" className="flex items-center gap-2 px-3 pb-1 text-xs">
      <span className="text-red-600 dark:text-red-400" aria-hidden="true">●</span>
      <span>
        Grabando {formatTimer(elapsed)} / {formatTimer(MAX_RECORD_SECONDS)}
      </span>
      <button type="button" className={btnDanger} onClick={onStop}>
        Detener
      </button>
      <button type="button" className={btnSecondary} onClick={onDiscard}>
        Descartar
      </button>
    </div>
  );
}
