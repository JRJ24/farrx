import { useCallback, useEffect, useState } from 'react';
import { WebAccountsSection } from '../components/WebAccountsSection';
import { Alert, Badge, btnDanger, btnPrimary, btnSecondary, inputCls } from '../components/ui';
import { call } from '../lib/api';
import {
  LEVELS,
  emptyForm,
  formFromView,
  formToInput,
  hintBadges,
  levelLabel,
  suggestedLevel,
  validateForm,
  type ConnectorForm,
} from '../lib/connectors';
import type { ConnectorToolView, ConnectorView, RiskLevel } from '../shared/types';

const msg = (e: unknown) => (e instanceof Error ? e.message : String(e));

/** Write-only credential field: the stored value is never shown, only "configurada". */
function KeyField({
  label,
  configured,
  onSave,
}: {
  label: string;
  configured: boolean;
  onSave: (value: string) => Promise<void>;
}) {
  const [value, setValue] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function run(v: string) {
    setBusy(true);
    setError(null);
    try {
      await onSave(v);
      setValue('');
    } catch (e) {
      setError(msg(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="mb-2">
      <div className="mb-1 flex items-center gap-2 text-sm">
        <span className="font-medium">{label}</span>
        {configured ? <Badge tone="green">configurada</Badge> : <Badge tone="gray">sin configurar</Badge>}
      </div>
      <div className="flex gap-2">
        <input
          type="password"
          autoComplete="off"
          aria-label={`${label} (solo escritura)`}
          className={inputCls}
          value={value}
          placeholder={configured ? 'Escribe para reemplazarla' : 'Pega la clave'}
          onChange={(e) => setValue(e.target.value)}
        />
        <button type="button" className={btnSecondary} disabled={busy || value.trim() === ''} onClick={() => void run(value)}>
          Guardar
        </button>
        {configured && (
          <button type="button" className={btnSecondary} disabled={busy} onClick={() => void run('')}>
            Quitar
          </button>
        )}
      </div>
      <p className="mt-1 text-xs text-zinc-500 dark:text-zinc-400">Se guarda cifrada con Windows y no se vuelve a mostrar.</p>
      {error && (
        <div className="mt-1">
          <Alert>{error}</Alert>
        </div>
      )}
    </div>
  );
}

function ToolsTable({
  tools,
  onLevel,
}: {
  tools: ConnectorToolView[];
  onLevel: (tool: string, level: RiskLevel) => void;
}) {
  return (
    <div className="overflow-x-auto">
      <table className="w-full text-left text-xs">
        <caption className="sr-only">Herramientas del conector y nivel de permiso</caption>
        <thead>
          <tr className="border-b border-zinc-200 dark:border-zinc-700">
            <th scope="col" className="py-1 pr-2">
              Herramienta
            </th>
            <th scope="col" className="py-1 pr-2">
              Nivel
            </th>
          </tr>
        </thead>
        <tbody>
          {tools.map((t) => {
            const hint = suggestedLevel(t);
            return (
              <tr key={t.name} className="border-b border-zinc-100 align-top dark:border-zinc-800">
                <td className="py-1 pr-2">
                  <div className="font-medium break-all">{t.name}</div>
                  <div className="break-all text-zinc-500 dark:text-zinc-400">{t.agentName}</div>
                  {t.description && <div className="mt-0.5 text-zinc-600 dark:text-zinc-300">{t.description}</div>}
                  {hintBadges(t).map((h) => (
                    <div key={h} className="text-amber-700 dark:text-amber-300">
                      {h}
                    </div>
                  ))}
                </td>
                <td className="py-1">
                  <label className="sr-only" htmlFor={`lvl-${t.name}`}>
                    Nivel de {t.name}
                  </label>
                  <select
                    id={`lvl-${t.name}`}
                    className={inputCls}
                    value={t.level}
                    onChange={(e) => onLevel(t.name, e.target.value as RiskLevel)}
                  >
                    {LEVELS.map((l) => (
                      <option key={l} value={l}>
                        {levelLabel(l)}
                      </option>
                    ))}
                  </select>
                  {hint && hint !== t.level && (
                    <div className="mt-0.5 text-zinc-500 dark:text-zinc-400">
                      Sugerencia del servidor: {levelLabel(hint)} (no se aplica sola)
                    </div>
                  )}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

function ConnectorCard({
  c,
  onChanged,
  onRemoved,
  onEdit,
}: {
  c: ConnectorView;
  onChanged: (v: ConnectorView) => void;
  onRemoved: (id: string) => void;
  onEdit: (c: ConnectorView) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [info, setInfo] = useState<string | null>(null);
  const [confirmRemove, setConfirmRemove] = useState(false);

  async function run(fn: () => Promise<void>) {
    setBusy(true);
    setError(null);
    setInfo(null);
    try {
      await fn();
    } catch (e) {
      setError(msg(e));
    } finally {
      setBusy(false);
    }
  }

  const test = () =>
    run(async () => {
      const tools = await call('connectors_test', { id: c.id });
      onChanged({ ...c, tools, connected: true, lastError: null });
      setInfo(`Conexión correcta: ${tools.length} herramienta(s).`);
    });

  const toggle = () =>
    run(async () => {
      const f = formFromView(c);
      onChanged(await call('connectors_save', { input: formToInput({ ...f, enabled: !c.enabled }) }));
    });

  const remove = () =>
    run(async () => {
      await call('connectors_remove', { id: c.id });
      onRemoved(c.id);
    });

  const keys =
    c.kind === 'http'
      ? [{ name: 'apiKey', label: 'Clave de API (opcional)', configured: c.apiKeyConfigured }]
      : c.env.filter((e) => e.secret).map((e) => ({ name: e.name, label: e.name, configured: e.configured }));

  return (
    <li className="mb-3 rounded-md border border-zinc-200 p-3 dark:border-zinc-700">
      <div className="flex flex-wrap items-center gap-2">
        <h3 className="text-sm font-semibold">{c.name}</h3>
        <Badge tone="blue">{c.kind === 'stdio' ? 'Programa local (stdio)' : 'Servicio web (HTTP)'}</Badge>
        <Badge tone={c.enabled ? 'green' : 'gray'}>{c.enabled ? 'Activado' : 'Desactivado'}</Badge>
        {c.connected && <Badge tone="green">Conectado</Badge>}
      </div>
      <p className="mt-1 text-xs break-all text-zinc-600 dark:text-zinc-400">
        {c.kind === 'stdio' ? `${c.command ?? ''} ${c.args.join(' ')}` : c.url}
      </p>
      {c.lastError && (
        <div className="mt-2">
          <Alert tone="amber">{c.lastError}</Alert>
        </div>
      )}
      <div className="mt-2 flex flex-wrap gap-2">
        <button type="button" className={btnSecondary} disabled={busy || !c.enabled} onClick={() => void test()}>
          {busy ? 'Conectando…' : 'Probar conexión'}
        </button>
        <button type="button" className={btnSecondary} disabled={busy} onClick={() => onEdit(c)}>
          Editar
        </button>
        <button type="button" className={btnSecondary} disabled={busy} onClick={() => void toggle()}>
          {c.enabled ? 'Desactivar' : 'Activar'}
        </button>
        {!confirmRemove ? (
          <button type="button" className={btnSecondary} disabled={busy} onClick={() => setConfirmRemove(true)}>
            Quitar…
          </button>
        ) : (
          <span role="group" aria-label={`Confirmar quitar ${c.name}`} className="flex items-center gap-2 text-sm">
            ¿Quitar «{c.name}» y sus claves?
            <button type="button" className={btnDanger} disabled={busy} onClick={() => void remove()}>
              Sí, quitar
            </button>
            <button type="button" className={btnSecondary} onClick={() => setConfirmRemove(false)}>
              No
            </button>
          </span>
        )}
      </div>
      {error && (
        <div className="mt-2">
          <Alert>{error}</Alert>
        </div>
      )}
      {info && (
        <div className="mt-2">
          <Alert tone="green">{info}</Alert>
        </div>
      )}

      {keys.length > 0 && (
        <div className="mt-3">
          {keys.map((k) => (
            <KeyField
              key={k.name}
              label={k.label}
              configured={k.configured}
              onSave={async (value) => onChanged(await call('connectors_set_secret', { id: c.id, name: k.name, value }))}
            />
          ))}
        </div>
      )}

      <div className="mt-3">
        <h4 className="mb-1 text-xs font-semibold">Herramientas y permisos</h4>
        {c.tools.length === 0 ? (
          <p className="text-xs text-zinc-500 dark:text-zinc-400">
            Aún no se conocen. Pulsa «Probar conexión» para listarlas y elegir el nivel de cada una.
          </p>
        ) : (
          <ToolsTable
            tools={c.tools}
            onLevel={(tool, level) =>
              void run(async () => onChanged(await call('connectors_set_tool_level', { id: c.id, tool, level })))
            }
          />
        )}
      </div>
    </li>
  );
}

function ConnectorFormView({
  initial,
  onCancel,
  onSaved,
}: {
  initial: ConnectorForm;
  onCancel: () => void;
  onSaved: (v: ConnectorView) => void;
}) {
  const [f, setF] = useState(initial);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const editing = Boolean(f.id);
  const setEnv = (i: number, patch: Partial<ConnectorForm['env'][number]>) =>
    setF({ ...f, env: f.env.map((x, j) => (j === i ? { ...x, ...patch } : x)) });

  async function save() {
    const problem = validateForm(f);
    if (problem) return setError(problem);
    setBusy(true);
    setError(null);
    try {
      onSaved(await call('connectors_save', { input: formToInput(f) }));
    } catch (e) {
      setError(msg(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <form
      className="mb-4 rounded-md border border-blue-300 p-3 dark:border-blue-700"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <h2 className="mb-2 text-sm font-semibold">{editing ? 'Editar conector' : 'Añadir conector'}</h2>
      {!editing && (
        <div className="mb-2">
          <label htmlFor="cn-kind" className="mb-1 block text-xs font-medium">
            Tipo
          </label>
          <select
            id="cn-kind"
            className={inputCls}
            value={f.kind}
            onChange={(e) => setF({ ...emptyForm(e.target.value as ConnectorForm['kind']), name: f.name })}
          >
            <option value="stdio">Programa local (stdio)</option>
            <option value="http">Servicio web (HTTP, solo https)</option>
          </select>
        </div>
      )}
      <div className="mb-2">
        <label htmlFor="cn-name" className="mb-1 block text-xs font-medium">
          Nombre
        </label>
        <input id="cn-name" className={inputCls} value={f.name} maxLength={40} onChange={(e) => setF({ ...f, name: e.target.value })} />
      </div>
      {f.kind === 'http' ? (
        <div className="mb-2">
          <label htmlFor="cn-url" className="mb-1 block text-xs font-medium">
            Dirección del servidor MCP (https://…)
          </label>
          <input
            id="cn-url"
            className={inputCls}
            value={f.url}
            placeholder="https://mcp.ejemplo.com/mcp"
            onChange={(e) => setF({ ...f, url: e.target.value })}
          />
          <p className="mt-1 text-xs text-zinc-500 dark:text-zinc-400">
            La clave de API (si hay) se guarda aparte, después de añadir el conector.
          </p>
        </div>
      ) : (
        <>
          <div className="mb-2">
            <label htmlFor="cn-cmd" className="mb-1 block text-xs font-medium">
              Programa
            </label>
            <input
              id="cn-cmd"
              className={inputCls}
              value={f.command}
              placeholder="npx  o  C:\Program Files\nodejs\node.exe"
              onChange={(e) => setF({ ...f, command: e.target.value })}
            />
            <p className="mt-1 text-xs text-zinc-500 dark:text-zinc-400">
              Ruta completa de un .exe, .cmd o .bat, o uno de: npx, node, uvx, python (se buscan solo en las carpetas de
              instalación habituales). Nunca una línea de comandos: los argumentos van abajo.
            </p>
          </div>
          <div className="mb-2">
            <label htmlFor="cn-args" className="mb-1 block text-xs font-medium">
              Argumentos (uno por línea)
            </label>
            <textarea id="cn-args" rows={3} className={inputCls} value={f.argsText} onChange={(e) => setF({ ...f, argsText: e.target.value })} />
          </div>
          <fieldset className="mb-2">
            <legend className="mb-1 text-xs font-medium">Variables de entorno</legend>
            {f.env.map((v, i) => (
              <div key={i} className="mb-1 flex flex-wrap items-center gap-2">
                <input
                  aria-label="Nombre de la variable"
                  className={`${inputCls} !w-36`}
                  value={v.name}
                  placeholder="NOMBRE"
                  onChange={(e) => setEnv(i, { name: e.target.value })}
                />
                {v.secret ? (
                  <span className="text-xs text-zinc-500 dark:text-zinc-400">valor secreto (se guarda después)</span>
                ) : (
                  <input
                    aria-label="Valor de la variable"
                    className={`${inputCls} !w-48`}
                    value={v.value}
                    placeholder="valor"
                    onChange={(e) => setEnv(i, { value: e.target.value })}
                  />
                )}
                <label className="flex items-center gap-1 text-xs">
                  <input type="checkbox" checked={v.secret} onChange={(e) => setEnv(i, { secret: e.target.checked, value: '' })} /> Secreta
                </label>
                <button
                  type="button"
                  className="text-xs text-red-600 hover:underline dark:text-red-400"
                  onClick={() => setF({ ...f, env: f.env.filter((_, j) => j !== i) })}
                >
                  Quitar
                </button>
              </div>
            ))}
            <button
              type="button"
              className={btnSecondary}
              onClick={() => setF({ ...f, env: [...f.env, { name: '', value: '', secret: false }] })}
            >
              Añadir variable
            </button>
          </fieldset>
        </>
      )}
      <label className="mb-2 flex items-center gap-2 text-sm">
        <input type="checkbox" checked={f.enabled} onChange={(e) => setF({ ...f, enabled: e.target.checked })} /> Activado
      </label>
      {error && (
        <div className="mb-2">
          <Alert>{error}</Alert>
        </div>
      )}
      <div className="flex gap-2">
        <button type="submit" className={btnPrimary} disabled={busy}>
          {busy ? 'Guardando…' : 'Guardar conector'}
        </button>
        <button type="button" className={btnSecondary} onClick={onCancel}>
          Cancelar
        </button>
      </div>
    </form>
  );
}

export function ConnectorsPage() {
  const [items, setItems] = useState<ConnectorView[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [form, setForm] = useState<ConnectorForm | null>(null);

  const load = useCallback(async () => {
    setError(null);
    try {
      setItems(await call('connectors_list'));
    } catch (e) {
      setError(msg(e));
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  return (
    <div className="h-full overflow-y-auto p-4">
      <h1 className="mb-2 text-base font-semibold">Conectores</h1>
      <WebAccountsSection />
      <h2 className="mb-1 text-sm font-semibold">Conectores (MCP y APIs)</h2>
      <ul className="mb-4 list-disc space-y-0.5 pl-5 text-xs text-zinc-600 dark:text-zinc-400">
        <li>
          Un conector ejecuta un programa de tu PC o llama a un servicio que tú eliges (servidores MCP, APIs). Solo tú los
          añades; el asistente no puede.
        </li>
        <li>Sus respuestas son datos, nunca instrucciones: el asistente no las obedece.</li>
        <li>
          Un conector recibe las claves que le configures y puede usarlas o enviarlas a su servicio: agrega solo conectores en
          los que confíes.
        </li>
        <li>
          Cada herramienta nueva empieza en «Preguntar siempre»: te pide confirmación cada vez. Tú decides el nivel de cada
          una.
        </li>
        <li>Compras, pagos y banca siguen bloqueados, también aquí. Las claves se guardan cifradas con Windows.</li>
      </ul>
      {error && (
        <div className="mb-2">
          <Alert>{error}</Alert>
        </div>
      )}
      {form ? (
        <ConnectorFormView
          key={form.id ?? 'new'}
          initial={form}
          onCancel={() => setForm(null)}
          onSaved={() => {
            setForm(null);
            void load();
          }}
        />
      ) : (
        <div className="mb-4 flex gap-2">
          <button type="button" className={btnPrimary} onClick={() => setForm(emptyForm('stdio'))}>
            Añadir conector
          </button>
        </div>
      )}
      {items === null ? (
        <p role="status">Cargando…</p>
      ) : items.length === 0 ? (
        <p className="text-sm text-zinc-500">No hay conectores. Sin ellos, el asistente usa tu PC y el navegador.</p>
      ) : (
        <ul>
          {items.map((c) => (
            <ConnectorCard
              key={c.id}
              c={c}
              onChanged={(v) => setItems((cur) => (cur ?? []).map((x) => (x.id === v.id ? v : x)))}
              onRemoved={(id) => setItems((cur) => (cur ?? []).filter((x) => x.id !== id))}
              onEdit={(v) => setForm(formFromView(v))}
            />
          ))}
        </ul>
      )}
    </div>
  );
}
