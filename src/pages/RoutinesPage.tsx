import { useCallback, useEffect, useState } from 'react';
import { Alert, Badge, btnDanger, btnPrimary, btnSecondary, inputCls } from '../components/ui';
import { call } from '../lib/api';
import {
  MIN_INTERVAL_MINUTES,
  WEEK_DAYS,
  describeSchedule,
  emptyRoutineForm,
  formFromRoutine,
  formToInput,
  formatLocal,
  statusLabel,
  statusTone,
  validateRoutineForm,
  type RoutineForm,
  type ScheduleKind,
} from '../lib/routines';
import type { Routine, RoutineRun } from '../shared/types';

const msg = (e: unknown) => (e instanceof Error ? e.message : String(e));

const KINDS: { value: ScheduleKind; label: string }[] = [
  { value: 'daily', label: 'Todos los días' },
  { value: 'weekly', label: 'Ciertos días de la semana' },
  { value: 'interval', label: 'Cada cierto tiempo' },
  { value: 'once', label: 'Una sola vez' },
];

function Field({ id, label, children, hint }: { id: string; label: string; children: React.ReactNode; hint?: string }) {
  return (
    <div className="mb-2">
      <label htmlFor={id} className="mb-0.5 block text-sm">{label}</label>
      {children}
      {hint && <p className="mt-0.5 text-xs text-zinc-500 dark:text-zinc-400">{hint}</p>}
    </div>
  );
}

function RoutineFormView({
  initial,
  onSaved,
  onCancel,
}: {
  initial: RoutineForm;
  onSaved: () => void;
  onCancel: () => void;
}) {
  const [f, setF] = useState(initial);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const set = <K extends keyof RoutineForm>(key: K, value: RoutineForm[K]) => setF((p) => ({ ...p, [key]: value }));

  async function save() {
    const problem = validateRoutineForm(f);
    if (problem) return setError(problem);
    setBusy(true);
    setError(null);
    try {
      await call('routines_save', { input: formToInput(f) });
      onSaved();
    } catch (e) {
      setError(msg(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form
      className="mb-4 rounded-md border border-zinc-200 p-3 dark:border-zinc-700"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <h2 className="mb-2 text-sm font-semibold">{f.id ? 'Editar rutina' : 'Nueva rutina'}</h2>
      <Field id="r-name" label="Nombre">
        <input id="r-name" className={inputCls} maxLength={60} value={f.name} onChange={(e) => set('name', e.target.value)} />
      </Field>
      <Field
        id="r-instruction"
        label="Qué debe hacer Farrx"
        hint="Se ejecuta sola, sin ti delante, con los mismos permisos y confirmaciones que el chat. Si una acción pide confirmación y no respondes en 5 minutos, se rechaza. No incluyas contraseñas."
      >
        <textarea id="r-instruction" rows={4} className={inputCls} maxLength={2000} value={f.instruction} onChange={(e) => set('instruction', e.target.value)} />
      </Field>
      <Field id="r-kind" label="Cuándo">
        <select id="r-kind" className={inputCls} value={f.kind} onChange={(e) => set('kind', e.target.value as ScheduleKind)}>
          {KINDS.map((k) => <option key={k.value} value={k.value}>{k.label}</option>)}
        </select>
      </Field>
      {(f.kind === 'daily' || f.kind === 'weekly') && (
        <Field id="r-time" label="Hora">
          <input id="r-time" type="time" className={inputCls} value={f.time} onChange={(e) => set('time', e.target.value)} />
        </Field>
      )}
      {f.kind === 'weekly' && (
        <fieldset className="mb-2">
          <legend className="mb-0.5 text-sm">Días</legend>
          <div className="flex flex-wrap gap-2">
            {WEEK_DAYS.map((d) => (
              <label key={d.value} className="flex items-center gap-1 text-sm">
                <input
                  type="checkbox"
                  checked={f.days.includes(d.value)}
                  onChange={(e) => set('days', e.target.checked ? [...f.days, d.value] : f.days.filter((x) => x !== d.value))}
                />
                {d.label}
              </label>
            ))}
          </div>
        </fieldset>
      )}
      {f.kind === 'interval' && (
        <div className="mb-2 grid grid-cols-2 gap-2">
          <Field id="r-interval" label="Cada" hint={`Mínimo ${MIN_INTERVAL_MINUTES} minutos.`}>
            <input id="r-interval" type="number" min={1} step={1} className={inputCls} value={f.intervalValue} onChange={(e) => set('intervalValue', e.target.value)} />
          </Field>
          <Field id="r-unit" label="Unidad">
            <select id="r-unit" className={inputCls} value={f.intervalUnit} onChange={(e) => set('intervalUnit', e.target.value === 'hours' ? 'hours' : 'minutes')}>
              <option value="minutes">minutos</option>
              <option value="hours">horas</option>
            </select>
          </Field>
        </div>
      )}
      {f.kind === 'once' && (
        <Field id="r-at" label="Fecha y hora">
          <input id="r-at" type="datetime-local" className={inputCls} value={f.at} onChange={(e) => set('at', e.target.value)} />
        </Field>
      )}
      <p className="mb-2 text-xs text-zinc-500 dark:text-zinc-400">
        Hora local de este PC. Si el PC está apagado o en reposo a esa hora, la ejecución se marca como «Perdida» y no se repite después.
      </p>
      <label className="mb-2 flex items-center gap-2 text-sm">
        <input type="checkbox" checked={f.enabled} onChange={(e) => set('enabled', e.target.checked)} />
        Activada
      </label>
      {error && <div className="mb-2"><Alert>{error}</Alert></div>}
      <div className="flex gap-2">
        <button type="submit" className={btnPrimary} disabled={busy}>{busy ? 'Guardando…' : 'Guardar rutina'}</button>
        <button type="button" className={btnSecondary} onClick={onCancel}>Cancelar</button>
      </div>
    </form>
  );
}

function History({ routine }: { routine: Routine }) {
  const [runs, setRuns] = useState<RoutineRun[] | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    call('routines_history', { id: routine.id, limit: 20 }).then(
      (r) => !cancelled && setRuns(r),
      (e: unknown) => !cancelled && setError(msg(e)),
    );
    return () => {
      cancelled = true;
    };
  }, [routine.id, routine.lastStatus, routine.lastRunAt]);

  if (error) return <Alert>{error}</Alert>;
  if (!runs) return <p className="text-xs">Cargando historial…</p>;
  if (runs.length === 0) return <p className="text-xs text-zinc-500 dark:text-zinc-400">Todavía no se ha ejecutado.</p>;
  return (
    <ul className="space-y-1" aria-label={`Historial de ${routine.name}`}>
      {runs.map((r) => (
        <li key={r.id} className="rounded border border-zinc-200 p-1.5 text-xs dark:border-zinc-700">
          <div className="flex flex-wrap items-center gap-2">
            <span>{formatLocal(r.startedAt)}</span>
            <Badge tone={statusTone(r.status)}>{statusLabel(r.status)}</Badge>
          </div>
          {r.summary && <p className="mt-0.5 whitespace-pre-wrap break-words text-zinc-600 dark:text-zinc-300">{r.summary}</p>}
        </li>
      ))}
    </ul>
  );
}

export function RoutinesPage() {
  const [routines, setRoutines] = useState<Routine[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [editing, setEditing] = useState<RoutineForm | null>(null);
  const [historyOf, setHistoryOf] = useState<string | null>(null);
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    try {
      setRoutines(await call('routines_list'));
      setError(null);
    } catch (e) {
      setError(msg(e));
    }
  }, []);

  useEffect(() => {
    void refresh();
    // Runs happen in the background: keep "último resultado" and "próxima ejecución" fresh.
    const timer = window.setInterval(() => void refresh(), 10_000);
    return () => window.clearInterval(timer);
  }, [refresh]);

  async function act(id: string, fn: () => Promise<void>) {
    setBusyId(id);
    setError(null);
    setNotice(null);
    try {
      await fn();
      await refresh();
    } catch (e) {
      setError(msg(e));
    } finally {
      setBusyId(null);
    }
  }

  const runNow = (r: Routine) =>
    act(r.id, async () => {
      const res = await call('routines_run_now', { id: r.id });
      setNotice(
        res.state === 'started'
          ? `«${r.name}» se está ejecutando. Mira el progreso en Actividad o en su conversación del Chat.`
          : `«${r.name}» está en cola: empezará cuando termine la tarea actual.`,
      );
    });

  return (
    <div className="h-full overflow-y-auto p-4">
      <div className="mb-3 flex items-center justify-between gap-2">
        <h1 className="text-base font-semibold">Rutinas</h1>
        {!editing && (
          <button type="button" className={btnPrimary} onClick={() => setEditing(emptyRoutineForm())}>
            Nueva rutina
          </button>
        )}
      </div>
      <p className="mb-3 text-xs text-zinc-500 dark:text-zinc-400">
        Una rutina es una tarea que Farrx ejecuta sola con un horario. Usa los mismos permisos y confirmaciones que el chat: nunca aprueba nada por ti.
        Con «Iniciar con Windows» activado (Configuración) se ejecutan aunque la ventana esté cerrada. También puedes pedirle a Farrx en el chat: «guarda esto como rutina cada lunes a las 9».
      </p>

      {editing && (
        <RoutineFormView
          initial={editing}
          onCancel={() => setEditing(null)}
          onSaved={() => {
            setEditing(null);
            void refresh();
          }}
        />
      )}
      {error && <div className="mb-2"><Alert>{error}</Alert></div>}
      {notice && <div className="mb-2"><Alert tone="blue">{notice}</Alert></div>}

      {routines === null && !error && <p role="status">Cargando…</p>}
      {routines?.length === 0 && !editing && (
        <p className="text-sm text-zinc-600 dark:text-zinc-400">Aún no tienes rutinas. Crea una con «Nueva rutina».</p>
      )}
      <ul className="space-y-2">
        {routines?.map((r) => (
          <li key={r.id} className="rounded-md border border-zinc-200 p-3 dark:border-zinc-700">
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-sm font-semibold">{r.name}</span>
              <Badge tone={r.enabled ? 'green' : 'gray'}>{r.enabled ? 'Activada' : 'Desactivada'}</Badge>
            </div>
            <p className="mt-1 text-sm">{describeSchedule(r.schedule)}</p>
            <p className="mt-0.5 line-clamp-2 whitespace-pre-wrap break-words text-xs text-zinc-600 dark:text-zinc-400">{r.instruction}</p>
            <dl className="mt-1 grid grid-cols-[auto_1fr] gap-x-2 text-xs">
              <dt className="text-zinc-500 dark:text-zinc-400">Próxima:</dt>
              <dd>{r.enabled ? (r.nextRunAt ? formatLocal(r.nextRunAt) : 'ninguna') : '—'}</dd>
              <dt className="text-zinc-500 dark:text-zinc-400">Última:</dt>
              <dd className="flex flex-wrap items-center gap-2">
                {formatLocal(r.lastRunAt)}
                <Badge tone={statusTone(r.lastStatus)}>{statusLabel(r.lastStatus)}</Badge>
              </dd>
            </dl>
            <div className="mt-2 flex flex-wrap items-center gap-2">
              <label className="flex items-center gap-1 text-xs">
                <input
                  type="checkbox"
                  checked={r.enabled}
                  disabled={busyId === r.id}
                  onChange={(e) => void act(r.id, async () => void (await call('routines_set_enabled', { id: r.id, enabled: e.target.checked })))}
                />
                Activada
              </label>
              <button type="button" className={btnSecondary} disabled={busyId === r.id} onClick={() => void runNow(r)}>Ejecutar ahora</button>
              <button type="button" className={btnSecondary} onClick={() => setEditing(formFromRoutine(r))}>Editar</button>
              <button type="button" className={btnSecondary} aria-expanded={historyOf === r.id} onClick={() => setHistoryOf(historyOf === r.id ? null : r.id)}>
                Historial
              </button>
              {confirmDelete === r.id ? (
                <span className="flex items-center gap-2 text-xs">
                  ¿Borrar «{r.name}» y su historial?
                  <button
                    type="button"
                    className={btnDanger}
                    disabled={busyId === r.id}
                    onClick={() =>
                      void act(r.id, async () => {
                        await call('routines_delete', { id: r.id });
                        setConfirmDelete(null);
                        setHistoryOf(null);
                      })
                    }
                  >
                    Sí, borrar
                  </button>
                  <button type="button" className={btnSecondary} onClick={() => setConfirmDelete(null)}>No</button>
                </span>
              ) : (
                <button type="button" className={btnSecondary} onClick={() => setConfirmDelete(r.id)}>Borrar</button>
              )}
            </div>
            {historyOf === r.id && (
              <div className="mt-2">
                <History routine={r} />
              </div>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}
