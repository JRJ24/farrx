import { useCallback, useEffect, useState } from 'react';
import { Alert, Badge, btnDanger, btnPrimary, btnSecondary, inputCls } from '../components/ui';
import { call } from '../lib/api';
import { formatTime } from '../lib/format';
import { MEMORY_MAX_CHARS, memorySourceLabel, validateMemoryText } from '../lib/memory';
import type { MemoryItem } from '../shared/types';

const msg = (e: unknown) => (e instanceof Error ? e.message : String(e));

export function MemoryPage() {
  const [items, setItems] = useState<MemoryItem[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [draft, setDraft] = useState('');
  const [editId, setEditId] = useState<number | null>(null);
  const [editText, setEditText] = useState('');
  const [confirmId, setConfirmId] = useState<number | null>(null);
  const [busy, setBusy] = useState(false);

  const refresh = useCallback(async () => {
    try {
      setItems(await call('memory_list'));
    } catch (e) {
      setError(msg(e));
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  async function run(fn: () => Promise<void>) {
    setBusy(true);
    setError(null);
    try {
      await fn();
      await refresh();
    } catch (e) {
      setError(msg(e));
    } finally {
      setBusy(false);
    }
  }

  async function add() {
    const problem = validateMemoryText(draft);
    if (problem) return setError(problem);
    await run(async () => {
      await call('memory_save', { id: null, text: draft.trim() });
      setDraft('');
    });
  }

  async function saveEdit(id: number) {
    const problem = validateMemoryText(editText);
    if (problem) return setError(problem);
    await run(async () => {
      await call('memory_save', { id, text: editText.trim() });
      setEditId(null);
    });
  }

  return (
    <div className="h-full overflow-y-auto p-4">
      <h1 className="mb-2 text-base font-semibold">Memoria</h1>
      <div className="mb-3"><Alert tone="blue">
        Aquí ves, editas y borras lo que Farrx recuerda de ti. Se guarda solo en este PC, pero cada tarea envía estas preferencias al proveedor de IA que elegiste para que las tenga en cuenta.
        Nunca guardes contraseñas, claves de API ni números de tarjeta: Farrx los rechaza.
      </Alert></div>

      <form
        className="mb-4"
        onSubmit={(e) => {
          e.preventDefault();
          void add();
        }}
      >
        <label htmlFor="mem-new" className="mb-0.5 block text-sm">Añadir una preferencia</label>
        <textarea
          id="mem-new"
          rows={2}
          className={inputCls}
          maxLength={MEMORY_MAX_CHARS}
          placeholder="Por ejemplo: Prefiero respuestas breves y que me hables de tú."
          value={draft}
          onChange={(e) => setDraft(e.target.value)}
        />
        <div className="mt-1 flex items-center justify-between">
          <span className="text-xs text-zinc-500 dark:text-zinc-400">{[...draft].length}/{MEMORY_MAX_CHARS}</span>
          <button type="submit" className={btnPrimary} disabled={busy || draft.trim() === ''}>Añadir</button>
        </div>
      </form>

      {error && <div className="mb-2"><Alert>{error}</Alert></div>}
      {items === null && !error && <p role="status">Cargando…</p>}
      {items?.length === 0 && <p className="text-sm text-zinc-600 dark:text-zinc-400">Todavía no hay nada guardado.</p>}
      <ul className="space-y-2">
        {items?.map((m) => (
          <li key={m.id} className="rounded-md border border-zinc-200 p-3 dark:border-zinc-700">
            {editId === m.id ? (
              <div>
                <label htmlFor={`mem-edit-${m.id}`} className="sr-only">Editar memoria</label>
                <textarea id={`mem-edit-${m.id}`} rows={3} className={inputCls} maxLength={MEMORY_MAX_CHARS} value={editText} onChange={(e) => setEditText(e.target.value)} />
                <div className="mt-1 flex gap-2">
                  <button type="button" className={btnPrimary} disabled={busy} onClick={() => void saveEdit(m.id)}>Guardar</button>
                  <button type="button" className={btnSecondary} onClick={() => setEditId(null)}>Cancelar</button>
                </div>
              </div>
            ) : (
              <>
                <p className="whitespace-pre-wrap break-words text-sm">{m.text}</p>
                <div className="mt-1 flex flex-wrap items-center gap-2 text-xs text-zinc-500 dark:text-zinc-400">
                  <Badge tone={m.source === 'agent' ? 'blue' : 'gray'}>{memorySourceLabel(m.source)}</Badge>
                  <span>{formatTime(m.updatedAt)}</span>
                </div>
                <div className="mt-2 flex flex-wrap items-center gap-2">
                  <button
                    type="button"
                    className={btnSecondary}
                    onClick={() => {
                      setEditId(m.id);
                      setEditText(m.text);
                      setConfirmId(null);
                      setError(null);
                    }}
                  >
                    Editar
                  </button>
                  {confirmId === m.id ? (
                    <span className="flex items-center gap-2 text-xs">
                      ¿Borrar esta memoria?
                      <button
                        type="button"
                        className={btnDanger}
                        disabled={busy}
                        onClick={() =>
                          void run(async () => {
                            await call('memory_delete', { id: m.id });
                            setConfirmId(null);
                          })
                        }
                      >
                        Sí, borrar
                      </button>
                      <button type="button" className={btnSecondary} onClick={() => setConfirmId(null)}>No</button>
                    </span>
                  ) : (
                    <button type="button" className={btnSecondary} onClick={() => setConfirmId(m.id)}>Borrar</button>
                  )}
                </div>
              </>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}
