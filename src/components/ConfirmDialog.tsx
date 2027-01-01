import { useEffect, useRef, useState } from 'react';
import { call } from '../lib/api';
import { isScreenshotConfirmation } from '../lib/chat-state';
import { levelLabel } from '../lib/format';
import type { ConfirmationRequest } from '../shared/types';
import { Alert, btnDanger, btnSecondary } from './ui';

interface Props {
  request: ConfirmationRequest;
  /** Called after the answer was delivered, so the queue can advance. */
  onAnswered: (id: string, approved: boolean) => void;
}

interface Move {
  from: string;
  to: string;
}

/** Extracts the list of moves from fs_move_batch details; null when the details have another shape. */
function parseMoves(details: string): Move[] | null {
  try {
    const v: unknown = JSON.parse(details);
    if (typeof v !== 'object' || v === null) return null;
    const moves = (v as { moves?: unknown }).moves;
    if (!Array.isArray(moves) || moves.length === 0) return null;
    const out: Move[] = [];
    for (const m of moves) {
      if (typeof m !== 'object' || m === null) return null;
      const { from, to } = m as { from?: unknown; to?: unknown };
      if (typeof from !== 'string' || typeof to !== 'string') return null;
      out.push({ from, to });
    }
    return out;
  } catch {
    return null;
  }
}

export function ConfirmDialog({ request, onAnswered }: Props) {
  const rejectRef = useRef<HTMLButtonElement>(null);
  const approveRef = useRef<HTMLButtonElement>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  // Bring attention and focus "Rechazar" every time a new request is shown.
  useEffect(() => {
    setBusy(false);
    setError(null);
    window.focus();
    rejectRef.current?.focus();
  }, [request.id]);

  async function respond(approved: boolean) {
    if (busy) return;
    setBusy(true);
    setError(null);
    try {
      await call('confirm_respond', { id: request.id, approved });
      onAnswered(request.id, approved);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      setBusy(false);
    }
  }

  function onKeyDown(e: React.KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault();
      void respond(false);
    } else if (e.key === 'Tab') {
      // Focus trap between the two buttons.
      e.preventDefault();
      const to = document.activeElement === rejectRef.current ? approveRef.current : rejectRef.current;
      to?.focus();
    }
  }

  const moves = parseMoves(request.details);
  const sendsScreenshot = isScreenshotConfirmation(request);

  const rows: [string, string][] = [
    ['Herramienta', request.tool],
    ['Acción', request.action],
    ['Destino', request.target],
    ['Nivel', levelLabel(request.level)],
    ['Motivo', request.reason],
  ];

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 p-3">
      <div
        role="alertdialog"
        aria-modal="true"
        aria-labelledby="confirm-title"
        aria-describedby="confirm-desc"
        onKeyDown={onKeyDown}
        className="flex max-h-full w-full max-w-md flex-col rounded-lg border border-zinc-300 bg-white p-4 shadow-xl dark:border-zinc-600 dark:bg-zinc-900"
      >
        <h2 id="confirm-title" className="mb-2 text-base font-semibold">
          Confirmación requerida
        </h2>
        <div id="confirm-desc" className="min-h-0 flex-1 overflow-y-auto">
          {sendsScreenshot && (
            <div
              role="note"
              className="mb-2 rounded-md bg-amber-200 px-2 py-1 text-sm font-semibold text-amber-950 dark:bg-amber-800 dark:text-amber-50"
            >
              ⚠ Esta acción envía una captura de pantalla al proveedor de IA que elegiste (o a tu modelo local). Si es un servicio en internet, la imagen sale de tu PC (los campos de contraseña se tapan).
            </div>
          )}
          <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-sm">
            {rows.map(([k, v]) => (
              <div key={k} className="contents">
                <dt className="font-medium text-zinc-500 dark:text-zinc-400">{k}</dt>
                <dd className="break-words">{v}</dd>
              </div>
            ))}
          </dl>
          {moves && (
            <>
              <p className="mt-2 mb-1 text-xs font-medium text-zinc-500 dark:text-zinc-400">
                Movimientos ({moves.length})
              </p>
              <ul className="max-h-48 space-y-1 overflow-auto rounded bg-zinc-100 p-2 text-xs dark:bg-zinc-950" aria-label="Movimientos">
                {moves.map((m, i) => (
                  <li key={i} className="break-all">
                    {m.from} → {m.to}
                  </li>
                ))}
              </ul>
            </>
          )}
          {moves ? (
            <details className="mt-2">
              <summary className="cursor-pointer text-xs font-medium text-zinc-500 dark:text-zinc-400">Detalles (texto original)</summary>
              <pre className="mt-1 max-h-48 overflow-auto rounded bg-zinc-100 p-2 font-mono text-xs break-all whitespace-pre-wrap dark:bg-zinc-950">
                {request.details}
              </pre>
            </details>
          ) : (
            <>
              <p className="mt-2 mb-1 text-xs font-medium text-zinc-500 dark:text-zinc-400">Detalles</p>
              <pre className="max-h-48 overflow-auto rounded bg-zinc-100 p-2 font-mono text-xs break-all whitespace-pre-wrap dark:bg-zinc-950">
                {request.details}
              </pre>
            </>
          )}
        </div>
        {error && (
          <div className="mt-2">
            <Alert>{error}</Alert>
          </div>
        )}
        <div className="mt-3 flex justify-end gap-2">
          <button ref={rejectRef} type="button" className={btnSecondary} disabled={busy} onClick={() => void respond(false)}>
            Rechazar
          </button>
          <button ref={approveRef} type="button" className={btnDanger} disabled={busy} onClick={() => void respond(true)}>
            Aprobar
          </button>
        </div>
      </div>
    </div>
  );
}
