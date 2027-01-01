import { useCallback, useEffect, useRef, useState } from 'react';
import { call, onWebAccountsLoginClosed } from '../lib/api';
import {
  allowedLabel,
  emptySiteForm,
  formatChecked,
  sessionNote,
  siteFormToInput,
  statusLabel,
  statusTone,
  validateSiteForm,
  type SiteForm,
} from '../lib/webAccounts';
import type { WebAccountView } from '../shared/types';
import { Alert, Badge, btnDanger, btnPrimary, btnSecondary, inputCls } from './ui';

const msg = (e: unknown) => (e instanceof Error ? e.message : String(e));

function AccountCard({
  a,
  busy,
  notice,
  error,
  onLogin,
  onVerify,
  onAllow,
  onRemove,
}: {
  a: WebAccountView;
  busy: 'login' | 'verify' | 'allow' | 'remove' | null;
  notice: string | null;
  error: string | null;
  onLogin: () => void;
  onVerify: () => void;
  onAllow: (readOnly: boolean) => void;
  onRemove: (removeDomain: boolean) => void;
}) {
  const [level, setLevel] = useState<'read' | 'write'>('read');
  const [confirming, setConfirming] = useState(false);
  const [removeDomain, setRemoveDomain] = useState(true);
  const note = sessionNote(a);

  return (
    <li className="mb-2 rounded-md border border-zinc-200 p-3 dark:border-zinc-700" aria-label={a.name}>
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-sm font-semibold">{a.name}</span>
        <Badge tone={statusTone(a.status)}>{statusLabel(a)}</Badge>
        <span className="text-xs text-zinc-500 dark:text-zinc-400">{formatChecked(a.checkedAt)}</span>
      </div>
      <p className="mt-0.5 text-xs text-zinc-500 dark:text-zinc-400">
        {a.domain} · {allowedLabel(a)}
      </p>
      {note && <p className="mt-1 text-xs text-zinc-600 dark:text-zinc-400">{note}</p>}
      <div className="mt-2 flex flex-wrap items-center gap-2">
        <button type="button" className={btnPrimary} disabled={busy !== null} onClick={onLogin}>
          {a.status === 'connected' ? 'Abrir' : 'Iniciar sesión'}
        </button>
        <button type="button" className={btnSecondary} disabled={busy !== null} onClick={onVerify}>
          {busy === 'verify' ? 'Verificando…' : 'Verificar'}
        </button>
        {!a.builtin && (
          <button type="button" className={btnSecondary} disabled={busy !== null} onClick={() => setConfirming(true)}>
            Quitar
          </button>
        )}
      </div>
      {!a.allowed && (
        <div className="mt-2 flex flex-wrap items-center gap-2 text-sm">
          {a.readOnlyFixed ? (
            <span className="text-xs">Nivel: solo lectura (siempre).</span>
          ) : (
            <select
              aria-label={`Nivel para ${a.name}`}
              className={`${inputCls} !w-auto`}
              value={level}
              onChange={(e) => setLevel(e.target.value as 'read' | 'write')}
            >
              <option value="read">Solo lectura</option>
              <option value="write">Lectura y escritura</option>
            </select>
          )}
          <button
            type="button"
            className={btnSecondary}
            disabled={busy !== null}
            onClick={() => onAllow(a.readOnlyFixed || level === 'read')}
          >
            Permitir que Farrx use {a.name}
          </button>
        </div>
      )}
      {confirming && (
        <div className="mt-2 rounded-md bg-zinc-50 p-2 text-sm dark:bg-zinc-800">
          <p>¿Quitar «{a.name}»? Tu sesión en ese sitio sigue en el perfil de Farrx Edge.</p>
          <label className="mt-1 flex items-center gap-2 text-xs">
            <input type="checkbox" checked={removeDomain} onChange={(e) => setRemoveDomain(e.target.checked)} />
            También quitar {a.domain} de los dominios permitidos
          </label>
          <div className="mt-2 flex gap-2">
            <button
              type="button"
              className={btnDanger}
              disabled={busy !== null}
              onClick={() => {
                setConfirming(false);
                onRemove(removeDomain);
              }}
            >
              Quitar sitio
            </button>
            <button type="button" className={btnSecondary} onClick={() => setConfirming(false)}>
              Cancelar
            </button>
          </div>
        </div>
      )}
      {notice && <p className="mt-2 text-xs text-blue-700 dark:text-blue-300">{notice}</p>}
      {error && (
        <div className="mt-2">
          <Alert>{error}</Alert>
        </div>
      )}
    </li>
  );
}

function SiteFormView({ onCancel, onSaved }: { onCancel: () => void; onSaved: (a: WebAccountView) => void }) {
  const [f, setF] = useState<SiteForm>(emptySiteForm());
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    const problem = validateSiteForm(f);
    if (problem) return setError(problem);
    setBusy(true);
    setError(null);
    try {
      onSaved(await call('web_accounts_add', { input: siteFormToInput(f) }));
    } catch (err) {
      setError(msg(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form onSubmit={(e) => void submit(e)} className="mb-3 rounded-md border border-zinc-200 p-3 dark:border-zinc-700" aria-label="Agregar sitio">
      <label className="mb-2 block text-sm">
        Nombre
        <input className={inputCls} value={f.name} maxLength={60} placeholder="Mi CRM" onChange={(e) => setF({ ...f, name: e.target.value })} />
      </label>
      <label className="mb-2 block text-sm">
        Dirección de inicio (https)
        <input className={inputCls} value={f.url} placeholder="https://miempresa.com/" onChange={(e) => setF({ ...f, url: e.target.value })} />
      </label>
      <label className="mb-2 block text-sm">
        Qué puede hacer Farrx
        <select className={inputCls} value={f.readOnly ? 'read' : 'write'} onChange={(e) => setF({ ...f, readOnly: e.target.value === 'read' })}>
          <option value="read">Solo lectura</option>
          <option value="write">Lectura y escritura</option>
        </select>
      </label>
      <p className="mb-2 text-xs text-zinc-500 dark:text-zinc-400">
        Al guardar, el sitio también se añade a los dominios permitidos con ese nivel. Compras, pagos y banca siguen bloqueados.
      </p>
      {error && (
        <div className="mb-2">
          <Alert>{error}</Alert>
        </div>
      )}
      <div className="flex gap-2">
        <button type="submit" className={btnPrimary} disabled={busy}>
          {busy ? 'Guardando…' : 'Guardar sitio'}
        </button>
        <button type="button" className={btnSecondary} onClick={onCancel}>
          Cancelar
        </button>
      </div>
    </form>
  );
}

/** "Cuentas web": one card per service, each with its own sign-in, status and Farrx access (S29). */
export function WebAccountsSection() {
  const [items, setItems] = useState<WebAccountView[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<Record<string, 'login' | 'verify' | 'allow' | 'remove'>>({});
  const [notes, setNotes] = useState<Record<string, string>>({});
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [adding, setAdding] = useState(false);

  const replace = useCallback((v: WebAccountView) => setItems((cur) => (cur ?? []).map((x) => (x.id === v.id ? v : x))), []);
  const setBusyOf = (id: string, v: 'login' | 'verify' | 'allow' | 'remove' | null) =>
    setBusy((cur) => {
      const n = { ...cur };
      if (v) n[id] = v;
      else delete n[id];
      return n;
    });
  const setErr = (id: string, e: string | null) =>
    setErrors((cur) => {
      const n = { ...cur };
      if (e) n[id] = e;
      else delete n[id];
      return n;
    });

  const load = useCallback(async () => {
    setError(null);
    try {
      setItems(await call('web_accounts_list'));
    } catch (e) {
      setError(msg(e));
    }
  }, []);

  const run = useCallback(
    async (id: string, kind: 'login' | 'verify' | 'allow' | 'remove', fn: () => Promise<void>) => {
      setBusyOf(id, kind);
      setErr(id, null);
      try {
        await fn();
      } catch (e) {
        setErr(id, msg(e));
      } finally {
        setBusyOf(id, null);
      }
    },
    [],
  );

  const verify = useCallback(
    (id: string) =>
      run(id, 'verify', async () => {
        setNotes((n) => ({ ...n, [id]: '' }));
        replace(await call('web_accounts_verify', { id }));
      }),
    [run, replace],
  );

  // When the user closes the Edge window, each service opened in it is verified automatically.
  const verifyRef = useRef(verify);
  verifyRef.current = verify;
  useEffect(() => {
    void load();
    let off: (() => void) | null = null;
    let cancelled = false;
    onWebAccountsLoginClosed((ids) => {
      void (async () => {
        for (const id of ids) await verifyRef.current(id);
      })();
    })
      .then((u) => (cancelled ? u() : (off = u)))
      .catch(() => {});
    return () => {
      cancelled = true;
      off?.();
    };
  }, [load]);

  return (
    <section aria-labelledby="cuentas-web" className="mb-6">
      <h2 id="cuentas-web" className="mb-1 text-sm font-semibold">
        Cuentas web
      </h2>
      <ul className="mb-3 list-disc space-y-0.5 pl-5 text-xs text-zinc-600 dark:text-zinc-400">
        <li>
          Inicia sesión una vez en cada servicio: se abre una ventana de Edge con el perfil propio de Farrx. Escribes tú; Farrx nunca
          ve tus contraseñas y la sesión solo vive en ese perfil.
        </li>
        <li>Cierra la ventana al terminar: Farrx comprueba la sesión solo (no se usa el navegador mientras esté abierta).</li>
        <li>«Verificar» solo comprueba si estás conectado; no lee tus datos.</li>
        <li>Para que Farrx pueda usar un servicio, además debe estar permitido (botón «Permitir que Farrx use…»).</li>
      </ul>
      {error && (
        <div className="mb-2">
          <Alert>{error}</Alert>
        </div>
      )}
      {items === null ? (
        <p role="status">Cargando…</p>
      ) : (
        <ul>
          {items.map((a) => (
            <AccountCard
              key={a.id}
              a={a}
              busy={busy[a.id] ?? null}
              notice={notes[a.id] || null}
              error={errors[a.id] ?? null}
              onLogin={() =>
                void run(a.id, 'login', async () => {
                  await call('web_accounts_open_login', { id: a.id });
                  setNotes((n) => ({
                    ...n,
                    [a.id]: `Se abrió Edge en ${a.name}. Inicia sesión y cierra la ventana: Farrx comprobará la sesión.`,
                  }));
                })
              }
              onVerify={() => void verify(a.id)}
              onAllow={(readOnly) =>
                void run(a.id, 'allow', async () => {
                  replace(await call('web_accounts_allow_domain', { id: a.id, readOnly }));
                })
              }
              onRemove={(removeDomain) =>
                void run(a.id, 'remove', async () => {
                  await call('web_accounts_remove', { id: a.id, removeDomain });
                  setItems((cur) => (cur ?? []).filter((x) => x.id !== a.id));
                })
              }
            />
          ))}
        </ul>
      )}
      {adding ? (
        <SiteFormView
          onCancel={() => setAdding(false)}
          onSaved={(a) => {
            setAdding(false);
            setItems((cur) => [...(cur ?? []), a]);
          }}
        />
      ) : (
        <button type="button" className={btnSecondary} onClick={() => setAdding(true)}>
          Agregar sitio
        </button>
      )}
    </section>
  );
}
