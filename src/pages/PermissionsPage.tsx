import { useEffect, useState } from 'react';
import { Alert, Section, btnPrimary, btnSecondary, inputCls } from '../components/ui';
import { call } from '../lib/api';
import { diffSettings, normalizeDomain } from '../lib/validation';
import type { AllowedDomain, ModifyMode, Settings } from '../shared/types';

interface Props {
  settings: Settings;
  onSettings: (s: Settings) => void;
}

function RemovableList({ items, label, onRemove, empty = 'Ninguno (nada permitido).' }: { items: string[]; label: string; onRemove: (i: number) => void; empty?: string }) {
  if (items.length === 0) return <p className="text-xs text-zinc-500">{empty}</p>;
  return (
    <ul className="space-y-1">
      {items.map((it, i) => (
        <li key={it + i} className="flex items-center justify-between gap-2 rounded border border-zinc-200 px-2 py-1 text-sm dark:border-zinc-700">
          <span className="min-w-0 break-all">{it}</span>
          <button
            type="button"
            aria-label={`Quitar ${label} ${it}`}
            className="text-xs text-red-600 hover:underline focus-visible:outline-2 focus-visible:outline-blue-500 dark:text-red-400"
            onClick={() => onRemove(i)}
          >
            Quitar
          </button>
        </li>
      ))}
    </ul>
  );
}

export function PermissionsPage({ settings, onSettings }: Props) {
  const [folders, setFolders] = useState(settings.allowedFolders);
  const [apps, setApps] = useState(settings.allowedApps);
  const [domains, setDomains] = useState<AllowedDomain[]>(settings.allowedDomains);
  const [blocked, setBlocked] = useState<string[]>(settings.blockedDomains);
  const [blockedInput, setBlockedInput] = useState('');
  const [mode, setMode] = useState<ModifyMode>(settings.modifyMode);
  const [appInput, setAppInput] = useState('');
  const [domainInput, setDomainInput] = useState('');
  const [domainRO, setDomainRO] = useState(false);
  const [fieldError, setFieldError] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    setFolders(settings.allowedFolders);
    setApps(settings.allowedApps);
    setDomains(settings.allowedDomains);
    setBlocked(settings.blockedDomains);
    setMode(settings.modifyMode);
  }, [settings]);

  const next: Settings = { ...settings, allowedFolders: folders, allowedApps: apps, allowedDomains: domains, blockedDomains: blocked, modifyMode: mode };
  const patch = diffSettings(settings, next);
  const dirty = Object.keys(patch).length > 0;

  async function addFolder() {
    setFieldError(null);
    try {
      const p = await call('dialog_pick_folder');
      if (p && !folders.includes(p)) setFolders([...folders, p]);
    } catch (e) {
      setFieldError(e instanceof Error ? e.message : String(e));
    }
  }

  function addApp() {
    const a = appInput.trim();
    if (!a) return setFieldError('Escribe el nombre de la aplicación.');
    if (apps.some((x) => x.toLowerCase() === a.toLowerCase())) return setFieldError('Esa aplicación ya está en la lista.');
    setFieldError(null);
    setApps([...apps, a]);
    setAppInput('');
  }

  function addDomain() {
    const d = normalizeDomain(domainInput);
    if (!d) return setFieldError('Dominio no válido. Usa minúsculas y sin esquema, p. ej. mail.google.com');
    if (domains.some((x) => x.domain === d)) return setFieldError('Ese dominio ya está en la lista.');
    setFieldError(null);
    setDomains([...domains, { domain: d, readOnly: domainRO }]);
    setDomainInput('');
    setDomainRO(false);
  }

  function addBlocked() {
    const d = normalizeDomain(blockedInput);
    if (!d) return setFieldError('Dominio no válido. Usa minúsculas y sin esquema, p. ej. tienda.ejemplo.com');
    if (blocked.includes(d)) return setFieldError('Ese dominio ya está bloqueado.');
    setFieldError(null);
    setBlocked([...blocked, d]);
    setBlockedInput('');
  }

  async function save() {
    setBusy(true);
    setError(null);
    setSaved(false);
    try {
      onSettings(await call('settings_update', { patch }));
      setSaved(true);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="h-full overflow-y-auto p-4">
      <h1 className="mb-2 text-base font-semibold">Permisos</h1>
      <ul className="mb-4 list-disc space-y-0.5 pl-5 text-xs text-zinc-600 dark:text-zinc-400">
        <li>Lectura: automática en las carpetas permitidas.</li>
        <li>Modificar: según la configuración de abajo.</li>
        <li>Borrar, enviar, publicar, instalar o ejecutar comandos: siempre con confirmación.</li>
        <li>Compras, pagos y banca: bloqueados siempre.</li>
      </ul>

      <Section title="Carpetas permitidas">
        <p className="mb-2 text-xs text-zinc-600 dark:text-zinc-400">
          Para probar «Organiza mi carpeta Descargas por tipo de archivo», añade tu carpeta Descargas
          (C:\Users\&lt;usuario&gt;\Downloads).
        </p>
        <RemovableList items={folders} label="carpeta" onRemove={(i) => setFolders(folders.filter((_, j) => j !== i))} />
        <button type="button" className={`${btnSecondary} mt-2`} onClick={() => void addFolder()}>
          Añadir carpeta…
        </button>
      </Section>

      <Section title="Aplicaciones permitidas">
        <p className="mb-2 text-xs text-zinc-600 dark:text-zinc-400">
          Cada entrada puede ser el nombre del ejecutable (notepad.exe), una ruta completa o un nombre común (Bloc de notas).
        </p>
        <RemovableList items={apps} label="aplicación" onRemove={(i) => setApps(apps.filter((_, j) => j !== i))} />
        <div className="mt-2 flex gap-2">
          <label className="sr-only" htmlFor="app-input">Nombre de la aplicación</label>
          <input id="app-input" className={inputCls} value={appInput} placeholder="notepad.exe" onChange={(e) => setAppInput(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && (e.preventDefault(), addApp())} />
          <button type="button" className={btnSecondary} onClick={addApp}>Añadir</button>
        </div>
      </Section>

      <Section title="Dominios permitidos">
        <RemovableList
          items={domains.map((d) => (d.readOnly ? `${d.domain} (solo lectura)` : d.domain))}
          label="dominio"
          onRemove={(i) => setDomains(domains.filter((_, j) => j !== i))}
        />
        <div className="mt-2 flex gap-2">
          <label className="sr-only" htmlFor="domain-input">Dominio</label>
          <input id="domain-input" className={inputCls} value={domainInput} placeholder="mail.google.com" onChange={(e) => setDomainInput(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && (e.preventDefault(), addDomain())} />
          <button type="button" className={btnSecondary} onClick={addDomain}>Añadir</button>
        </div>
        <label className="mt-1 flex items-center gap-2 text-sm">
          <input type="checkbox" checked={domainRO} onChange={(e) => setDomainRO(e.target.checked)} /> Solo lectura
        </label>
      </Section>

      <Section title="Bloqueados siempre (compras, pagos, banca)">
        <p className="mb-2 text-xs text-zinc-600 dark:text-zinc-400">
          Farrx ya bloquea PayPal, Stripe, bancos y páginas de pago conocidas, y esa lista no se puede quitar.
          Aquí añades más dominios que nunca debe tocar, aunque estén en tu lista permitida; también se vigilan
          en los datos que se envían a los conectores.
        </p>
        <RemovableList items={blocked} label="dominio bloqueado" empty="Ninguno añadido por ti." onRemove={(i) => setBlocked(blocked.filter((_, j) => j !== i))} />
        <div className="mt-2 flex gap-2">
          <label className="sr-only" htmlFor="blocked-input">Dominio a bloquear</label>
          <input id="blocked-input" className={inputCls} value={blockedInput} placeholder="tienda.ejemplo.com" onChange={(e) => setBlockedInput(e.target.value)} onKeyDown={(e) => e.key === 'Enter' && (e.preventDefault(), addBlocked())} />
          <button type="button" className={btnSecondary} onClick={addBlocked}>Bloquear</button>
        </div>
      </Section>

      {fieldError && <div className="mb-3"><Alert tone="amber">{fieldError}</Alert></div>}

      <Section title="Acciones de modificación">
        <label htmlFor="modify-mode" className="sr-only">Modo de modificación</label>
        <select id="modify-mode" className={inputCls} value={mode} onChange={(e) => setMode(e.target.value as ModifyMode)}>
          <option value="confirm">Confirmar cada modificación</option>
          <option value="auto">Automático</option>
        </select>
      </Section>

      {error && <div className="mb-2"><Alert>{error}</Alert></div>}
      {saved && !dirty && <div className="mb-2"><Alert tone="green">Cambios guardados.</Alert></div>}
      <button type="button" className={btnPrimary} disabled={!dirty || busy} onClick={() => void save()}>
        {busy ? 'Guardando…' : 'Guardar cambios'}
      </button>
    </div>
  );
}
