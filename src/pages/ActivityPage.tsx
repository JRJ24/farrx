import { useCallback, useEffect, useState } from 'react';
import { Alert, Badge, btnSecondary, type Tone } from '../components/ui';
import { call } from '../lib/api';
import { decisionLabel, formatEgress, formatTime } from '../lib/format';
import type { AuditDecision, AuditEntry, EgressEntry } from '../shared/types';

const PAGE = 25;
const TONE: Record<AuditDecision, Tone> = {
  allowed: 'green',
  confirmed: 'blue',
  rejected: 'amber',
  denied: 'red',
  'n/a': 'gray',
};

type Tab = 'audit' | 'egress';

export function ActivityPage() {
  const [tab, setTab] = useState<Tab>('audit');
  const [offset, setOffset] = useState(0);
  const [audit, setAudit] = useState<AuditEntry[]>([]);
  const [egress, setEgress] = useState<EgressEntry[]>([]);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    setLoading(true);
    setError(null);
    try {
      if (tab === 'audit') setAudit(await call('audit_list', { limit: PAGE, offset }));
      else setEgress(await call('egress_list', { limit: PAGE, offset }));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  }, [tab, offset]);

  useEffect(() => {
    void load();
  }, [load]);

  const count = tab === 'audit' ? audit.length : egress.length;

  return (
    <div className="flex h-full flex-col">
      <div className="flex items-center gap-2 border-b border-zinc-200 px-3 py-1.5 dark:border-zinc-700">
        <div role="tablist" aria-label="Actividad" className="flex flex-1 gap-1">
          {(
            [
              ['audit', 'Acciones'],
              ['egress', 'Datos enviados'],
            ] as const
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              role="tab"
              aria-selected={tab === id}
              onClick={() => {
                setTab(id);
                setOffset(0);
              }}
              className={`rounded px-2 py-1 text-sm focus-visible:outline-2 focus-visible:outline-blue-500 ${
                tab === id ? 'bg-zinc-200 font-semibold dark:bg-zinc-700' : 'hover:bg-zinc-100 dark:hover:bg-zinc-800'
              }`}
            >
              {label}
            </button>
          ))}
        </div>
        <button type="button" className={btnSecondary} onClick={() => void load()} disabled={loading}>
          Actualizar
        </button>
      </div>
      <div role="tabpanel" className="min-h-0 flex-1 overflow-y-auto px-3 py-2">
        {error && <Alert>{error}</Alert>}
        {loading && <p role="status" className="text-sm text-zinc-500">Cargando…</p>}
        {!loading && !error && count === 0 && (
          <p className="text-sm text-zinc-500">{offset > 0 ? 'No hay más registros.' : 'Sin registros todavía.'}</p>
        )}
        <ul className="space-y-1.5">
          {tab === 'audit' &&
            audit.map((a) => (
              <li key={a.id} className="rounded-md border border-zinc-200 p-2 text-xs dark:border-zinc-700">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-zinc-500">{formatTime(a.ts)}</span>
                  <Badge tone={TONE[a.decision] ?? 'gray'}>{decisionLabel(a.decision)}</Badge>
                </div>
                <p className="mt-0.5 text-sm font-medium break-words">{a.action}</p>
                <p className="break-all text-zinc-600 dark:text-zinc-400">
                  {a.tool ? `${a.tool} · ` : ''}
                  {a.target ?? '—'}
                </p>
                {a.outcome && <p className="break-words">Resultado: {a.outcome}</p>}
              </li>
            ))}
          {tab === 'egress' &&
            egress.map((e) => (
              <li
                key={e.id}
                className={`rounded-md border p-2 text-xs ${
                  e.imageCount > 0
                    ? 'border-amber-400 bg-amber-50 dark:bg-amber-950'
                    : 'border-zinc-200 dark:border-zinc-700'
                }`}
              >
                <span className="text-zinc-500">{formatTime(e.ts)}</span> · {e.provider} · {e.model}
                <p className={`text-sm ${e.imageCount > 0 ? 'font-semibold' : 'font-medium'}`}>{formatEgress(e)}</p>
                {e.summary && <p className="break-words text-zinc-600 dark:text-zinc-400">{e.summary}</p>}
              </li>
            ))}
        </ul>
      </div>
      <div className="flex items-center justify-between border-t border-zinc-200 px-3 py-1.5 dark:border-zinc-700">
        <button type="button" className={btnSecondary} disabled={offset === 0 || loading} onClick={() => setOffset(Math.max(0, offset - PAGE))}>
          Anterior
        </button>
        <span className="text-xs text-zinc-500">Página {offset / PAGE + 1}</span>
        <button type="button" className={btnSecondary} disabled={count < PAGE || loading} onClick={() => setOffset(offset + PAGE)}>
          Siguiente
        </button>
      </div>
    </div>
  );
}
