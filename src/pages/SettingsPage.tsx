import { useCallback, useEffect, useState } from 'react';
import { Alert, Badge, Section, btnPrimary, btnSecondary, inputCls } from '../components/ui';
import { ProgressBar, VoiceConsentDialog } from '../components/Dictation';
import { call, onUpdateProgress } from '../lib/api';
import { useVoiceModel } from '../lib/dictation';
import { formatMb } from '../lib/voice';
import { checkMessage, formatNotes, formatUpdateDate, progressMessage, updatePercent } from '../lib/updates';
import { diffSettings } from '../lib/validation';
import type { SecretsStatus, Settings, ShortcutStatus, ThemeMode, UpdateInfo, UpdateProgress, UpdateStatus } from '../shared/types';

interface Props {
  settings: Settings;
  onSettings: (s: Settings) => void;
}

const MODELS = ['claude-sonnet-5-6', 'claude-opus-5-6', 'claude-haiku-5-5', 'claude-fable-5-2'];

function Field({ id, label, children, hint }: { id: string; label: string; children: React.ReactNode; hint?: string }) {
  return (
    <div className="mb-2">
      <label htmlFor={id} className="mb-0.5 block text-sm">{label}</label>
      {children}
      {hint && <p className="mt-0.5 text-xs text-zinc-500 dark:text-zinc-400">{hint}</p>}
    </div>
  );
}

export function SettingsPage({ settings, onSettings }: Props) {
  const [model, setModel] = useState(settings.model);
  const [maxSteps, setMaxSteps] = useState(String(settings.maxSteps));
  const [maxCost, setMaxCost] = useState(String(settings.maxCostUsd));
  const [theme, setTheme] = useState<ThemeMode>(settings.theme);
  const [confirmShots, setConfirmShots] = useState(settings.confirmScreenshots);
  const [toggleKey, setToggleKey] = useState(settings.shortcuts.toggleWindow);
  const [stopKey, setStopKey] = useState(settings.shortcuts.stopAll);
  const [startWithWindows, setStartWithWindows] = useState(settings.startWithWindows);
  const [voiceAutoSend, setVoiceAutoSend] = useState(settings.voiceAutoSend);
  const [voiceKey, setVoiceKey] = useState(settings.voiceShortcut);
  const [consent, setConsent] = useState(false);
  const voice = useVoiceModel();
  const [error, setError] = useState<string | null>(null);
  const [saved, setSaved] = useState(false);
  const [busy, setBusy] = useState(false);

  const [secrets, setSecrets] = useState<SecretsStatus | null>(null);
  const [keyInput, setKeyInput] = useState('');
  const [keyError, setKeyError] = useState<string | null>(null);
  const [keyBusy, setKeyBusy] = useState(false);
  const [shortcuts, setShortcuts] = useState<ShortcutStatus | null>(null);
  const [pinned, setPinned] = useState(false);
  const [pinError, setPinError] = useState<string | null>(null);
  const [loginError, setLoginError] = useState<string | null>(null);
  const [loginOpened, setLoginOpened] = useState(false);

  const [upd, setUpd] = useState<UpdateStatus | null>(null);
  const [updInfo, setUpdInfo] = useState<UpdateInfo | null>(null);
  const [updBusy, setUpdBusy] = useState(false);
  const [updProgress, setUpdProgress] = useState<UpdateProgress | null>(null);
  const [updError, setUpdError] = useState<string | null>(null);
  const [updConfirm, setUpdConfirm] = useState(false);

  useEffect(() => {
    let alive = true;
    let off: (() => void) | undefined;
    call('updates_status').then(
      (s) => {
        if (!alive) return;
        setUpd(s);
        if (s.pending) setUpdInfo(s.pending);
      },
      (e: unknown) => alive && setUpdError(e instanceof Error ? e.message : String(e)),
    );
    onUpdateProgress(setUpdProgress).then(
      (u) => (alive ? (off = u) : u()),
      () => undefined,
    );
    return () => {
      alive = false;
      off?.();
    };
  }, []);

  async function checkUpdates() {
    setUpdBusy(true);
    setUpdError(null);
    setUpdConfirm(false);
    try {
      setUpdInfo(await call('updates_check'));
    } catch (e) {
      setUpdInfo(null);
      setUpdError(e instanceof Error ? e.message : String(e));
    } finally {
      setUpdBusy(false);
    }
  }

  async function installUpdate(version: string) {
    setUpdBusy(true);
    setUpdError(null);
    setUpdConfirm(false);
    try {
      await call('updates_install', { version });
    } catch (e) {
      setUpdProgress(null);
      setUpdError(e instanceof Error ? e.message : String(e));
    } finally {
      setUpdBusy(false);
    }
  }

  async function toggleAutoCheck(enabled: boolean) {
    setUpdError(null);
    try {
      await call('updates_set_auto_check', { enabled });
      setUpd((s) => (s ? { ...s, autoCheck: enabled } : s));
    } catch (e) {
      setUpdError(e instanceof Error ? e.message : String(e));
    }
  }

  const refreshStatus = useCallback(async () => {
    try {
      setSecrets(await call('secrets_status'));
      setShortcuts(await call('app_shortcut_status'));
    } catch (e) {
      setKeyError(e instanceof Error ? e.message : String(e));
    }
  }, []);

  useEffect(() => {
    void refreshStatus();
  }, [refreshStatus]);

  useEffect(() => {
    setModel(settings.model);
    setMaxSteps(String(settings.maxSteps));
    setMaxCost(String(settings.maxCostUsd));
    setTheme(settings.theme);
    setConfirmShots(settings.confirmScreenshots);
    setToggleKey(settings.shortcuts.toggleWindow);
    setStopKey(settings.shortcuts.stopAll);
    setStartWithWindows(settings.startWithWindows);
    setVoiceAutoSend(settings.voiceAutoSend);
    setVoiceKey(settings.voiceShortcut);
  }, [settings]);

  async function saveKey() {
    if (!keyInput.trim()) return;
    setKeyBusy(true);
    setKeyError(null);
    try {
      setSecrets(await call('secrets_set_api_key', { apiKey: keyInput.trim() }));
      setKeyInput('');
    } catch (e) {
      setKeyError(e instanceof Error ? e.message : String(e));
    } finally {
      setKeyBusy(false);
    }
  }

  async function clearKey() {
    setKeyBusy(true);
    setKeyError(null);
    try {
      setSecrets(await call('secrets_clear_api_key'));
    } catch (e) {
      setKeyError(e instanceof Error ? e.message : String(e));
    } finally {
      setKeyBusy(false);
    }
  }

  async function togglePinned(v: boolean) {
    setPinError(null);
    try {
      await call('window_set_pinned', { pinned: v });
      setPinned(v);
    } catch (e) {
      setPinError(e instanceof Error ? e.message : String(e));
    }
  }

  async function openLogin() {
    setLoginError(null);
    setLoginOpened(false);
    try {
      await call('browser_open_login', {});
      setLoginOpened(true);
    } catch (e) {
      setLoginError(e instanceof Error ? e.message : String(e));
    }
  }

  async function save() {
    setError(null);
    setSaved(false);
    const steps = Number(maxSteps);
    const cost = Number(maxCost);
    if (!Number.isInteger(steps) || steps < 1) return setError('El máximo de pasos debe ser un entero mayor que 0.');
    if (!Number.isFinite(cost) || cost <= 0) return setError('El gasto máximo debe ser mayor que 0.');
    const next: Settings = {
      ...settings,
      model: model.trim(),
      maxSteps: steps,
      maxCostUsd: cost,
      theme,
      confirmScreenshots: confirmShots,
      shortcuts: { toggleWindow: toggleKey.trim(), stopAll: stopKey.trim() },
      startWithWindows,
      voiceAutoSend,
      voiceShortcut: voiceKey.trim(),
    };
    const patch = diffSettings(settings, next);
    if (Object.keys(patch).length === 0) return setSaved(true);
    setBusy(true);
    try {
      onSettings(await call('settings_update', { patch }));
      setSaved(true);
      setShortcuts(await call('app_shortcut_status'));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="h-full overflow-y-auto p-4">
      <h1 className="mb-3 text-base font-semibold">Configuración</h1>

      <Section title="Clave de API de Claude">
        <p className="mb-1 flex flex-wrap items-center gap-2 text-xs">
          {secrets ? (
            <>
              <Badge tone={secrets.apiKeyConfigured ? 'green' : 'amber'}>
                {secrets.apiKeyConfigured ? 'Clave configurada' : 'Sin clave'}
              </Badge>
              <Badge tone={secrets.encryptionAvailable ? 'green' : 'red'}>
                {secrets.encryptionAvailable ? 'Cifrado del sistema disponible' : 'Cifrado del sistema no disponible'}
              </Badge>
            </>
          ) : (
            'Cargando estado…'
          )}
        </p>
        <Field id="api-key" label="Nueva clave" hint="Se guarda cifrada y nunca se vuelve a mostrar.">
          <input id="api-key" type="password" autoComplete="off" spellCheck={false} className={inputCls} value={keyInput} onChange={(e) => setKeyInput(e.target.value)} />
        </Field>
        <div className="flex gap-2">
          <button type="button" className={btnPrimary} disabled={keyBusy || keyInput.trim() === ''} onClick={() => void saveKey()}>
            Guardar clave
          </button>
          <button type="button" className={btnSecondary} disabled={keyBusy || !secrets?.apiKeyConfigured} onClick={() => void clearKey()}>
            Borrar clave
          </button>
        </div>
        {keyError && <div className="mt-2"><Alert>{keyError}</Alert></div>}
      </Section>

      <Section title="Agente">
        <Field id="model" label="Modelo" hint={`Disponibles: ${MODELS.join(', ')}`}>
          <input id="model" list="model-ids" className={inputCls} value={model} onChange={(e) => setModel(e.target.value)} />
          <datalist id="model-ids">{MODELS.map((m) => <option key={m} value={m} />)}</datalist>
        </Field>
        <div className="grid grid-cols-2 gap-2">
          <Field id="max-steps" label="Máximo de pasos">
            <input id="max-steps" type="number" min={1} step={1} className={inputCls} value={maxSteps} onChange={(e) => setMaxSteps(e.target.value)} />
          </Field>
          <Field id="max-cost" label="Gasto máximo (USD)">
            <input id="max-cost" type="number" min={0} step="0.1" className={inputCls} value={maxCost} onChange={(e) => setMaxCost(e.target.value)} />
          </Field>
        </div>
        <label className="flex items-center gap-2 text-sm">
          <input type="checkbox" checked={confirmShots} onChange={(e) => setConfirmShots(e.target.checked)} />
          Confirmar antes de enviar capturas de pantalla
        </label>
      </Section>

      <Section title="Apariencia">
        <Field id="theme" label="Tema">
          <select id="theme" className={inputCls} value={theme} onChange={(e) => setTheme(e.target.value as ThemeMode)}>
            <option value="system">Sistema</option>
            <option value="light">Claro</option>
            <option value="dark">Oscuro</option>
          </select>
        </Field>
        <label className="flex items-center gap-2 text-sm">
          <input type="checkbox" checked={pinned} onChange={(e) => void togglePinned(e.target.checked)} />
          Mantener encima
        </label>
        <p className="text-xs text-zinc-500 dark:text-zinc-400">Solo aplica a esta sesión.</p>
        {pinError && <Alert>{pinError}</Alert>}
      </Section>

      <Section title="Navegador">
        <p className="mb-2 text-xs text-zinc-500 dark:text-zinc-400">
          Farrx usa un perfil de navegador propio. Inicia sesión una vez y la sesión se conserva en ese perfil.
          Farrx nunca ve tus contraseñas: escribes tú en la ventana de Edge. Cierra esa ventana cuando termines;
          mientras esté abierta, Farrx no puede usar el navegador.
        </p>
        <button type="button" className={btnSecondary} onClick={() => void openLogin()}>
          Iniciar sesión en mis cuentas (Gmail, Drive, Asana, WhatsApp)
        </button>
        {loginOpened && <p className="mt-2 text-xs">Ventana abierta. Inicia sesión y ciérrala al terminar.</p>}
        {loginError && <div className="mt-2"><Alert>{loginError}</Alert></div>}
      </Section>

      <Section title="Inicio">
        <label className="flex items-center gap-2 text-sm">
          <input type="checkbox" checked={startWithWindows} onChange={(e) => setStartWithWindows(e.target.checked)} />
          Iniciar con Windows (minimizado)
        </label>
        <p className="mt-0.5 text-xs text-zinc-500 dark:text-zinc-400">
          Farrx arranca oculto en la bandeja para que tus rutinas se ejecuten aunque la ventana esté cerrada. Se aplica al guardar.
        </p>
      </Section>

      <Section title="Voz">
        <p className="mb-2 text-xs text-zinc-500 dark:text-zinc-400">
          El dictado usa un modelo local (Whisper base). El audio se procesa solo en tu PC y nunca se envía a internet;
          el texto dictado va a la caja de mensaje para que lo revises.
        </p>
        <p className="mb-2 flex flex-wrap items-center gap-2 text-xs">
          {!voice.status ? (
            'Cargando estado…'
          ) : voice.status.model.state === 'ready' ? (
            <Badge tone="green">Modelo instalado ({formatMb(voice.status.model.sizeBytes)})</Badge>
          ) : voice.status.model.state === 'downloading' ? (
            <Badge tone="blue">Descargando…</Badge>
          ) : voice.status.model.state === 'error' ? (
            <Badge tone="red">Error: {voice.status.model.message}</Badge>
          ) : (
            <Badge tone="amber">Modelo no instalado (≈{formatMb(voice.status.sizeToDownloadBytes)} por descargar)</Badge>
          )}
        </p>
        {voice.status?.model.state === 'downloading' && (
          <div className="mb-2">
            <ProgressBar received={voice.status.model.received} total={voice.status.model.total} />
          </div>
        )}
        <div className="mb-2 flex gap-2">
          {voice.status?.model.state === 'downloading' ? (
            <button type="button" className={btnSecondary} onClick={() => void voice.cancel()}>
              Cancelar descarga
            </button>
          ) : voice.status?.model.state === 'ready' ? (
            <button type="button" className={btnSecondary} onClick={() => void voice.remove()}>
              Borrar modelo
            </button>
          ) : (
            <button type="button" className={btnSecondary} disabled={!voice.status} onClick={() => setConsent(true)}>
              Descargar modelo
            </button>
          )}
        </div>
        {voice.error && <div className="mb-2"><Alert>{voice.error}</Alert></div>}
        <label className="flex items-center gap-2 text-sm">
          <input type="checkbox" checked={voiceAutoSend} onChange={(e) => setVoiceAutoSend(e.target.checked)} />
          Enviar automáticamente lo dictado
        </label>
        <p className="mb-2 text-xs text-zinc-500 dark:text-zinc-400">
          Desactivado por defecto: primero revisas el texto y lo envías tú. Se aplica al guardar.
        </p>
        <Field id="sc-voice" label="Atajo para dictar (empieza y termina la grabación)">
          <input id="sc-voice" className={inputCls} value={voiceKey} onChange={(e) => setVoiceKey(e.target.value)} />
          {shortcuts && <ShortcutBadge ok={shortcuts.voice} />}
        </Field>
      </Section>
      {consent && (
        <VoiceConsentDialog
          onAccept={() => {
            setConsent(false);
            void voice.download();
          }}
          onDecline={() => setConsent(false)}
        />
      )}

      <Section title="Actualizaciones">
        <p className="mb-2 flex flex-wrap items-center gap-2 text-xs">
          {upd ? (
            <>
              <Badge tone="gray">Versión {upd.currentVersion}</Badge>
              {!upd.configured && <Badge tone="amber">Actualizaciones no configuradas</Badge>}
            </>
          ) : (
            'Cargando estado…'
          )}
        </p>
        <div className="mb-2 flex gap-2">
          <button type="button" className={btnSecondary} disabled={updBusy || !upd} onClick={() => void checkUpdates()}>
            Buscar actualizaciones
          </button>
        </div>
        {updInfo && upd && (
          <div className="mb-2">
            <Alert tone={updInfo.available ? 'blue' : 'green'}>{checkMessage(updInfo, upd.currentVersion)}</Alert>
            {updInfo.available && updInfo.version && (
              <div className="mt-2 text-sm">
                {formatUpdateDate(updInfo.date) && <p className="text-xs">Publicada el {formatUpdateDate(updInfo.date)}</p>}
                {formatNotes(updInfo.notes) && <p className="mt-1 whitespace-pre-wrap text-xs">{formatNotes(updInfo.notes)}</p>}
                {!updConfirm ? (
                  <button type="button" className={`${btnPrimary} mt-2`} disabled={updBusy} onClick={() => setUpdConfirm(true)}>
                    Instalar versión {updInfo.version}
                  </button>
                ) : (
                  <div className="mt-2 flex flex-wrap items-center gap-2">
                    <span className="text-xs">
                      Se descargará, se verificará su firma y Farrx se reiniciará. Se detendrán las tareas en curso.
                    </span>
                    <button type="button" className={btnPrimary} disabled={updBusy} onClick={() => void installUpdate(updInfo.version as string)}>
                      Confirmar e instalar
                    </button>
                    <button type="button" className={btnSecondary} onClick={() => setUpdConfirm(false)}>
                      Cancelar
                    </button>
                  </div>
                )}
              </div>
            )}
          </div>
        )}
        {updProgress && (
          <div className="mb-2">
            <p className="mb-1 text-xs" role="status">{progressMessage(updProgress)}</p>
            {updProgress.phase === 'downloading' && (
              <div
                role="progressbar"
                aria-label="Descarga de la actualización"
                aria-valuemin={0}
                aria-valuemax={100}
                aria-valuenow={updatePercent(updProgress.received, updProgress.total) ?? undefined}
                className="h-2 w-full overflow-hidden rounded bg-zinc-200 dark:bg-zinc-700"
              >
                <div className="h-full bg-blue-600" style={{ width: `${updatePercent(updProgress.received, updProgress.total) ?? 100}%` }} />
              </div>
            )}
          </div>
        )}
        {updError && <div className="mb-2"><Alert>{updError}</Alert></div>}
        <label className="flex items-center gap-2 text-sm">
          <input type="checkbox" checked={upd?.autoCheck ?? true} disabled={!upd} onChange={(e) => void toggleAutoCheck(e.target.checked)} />
          Buscar actualizaciones al iniciar
        </label>
        <p className="mt-0.5 text-xs text-zinc-500 dark:text-zinc-400">
          Solo avisa: nunca instala sin que lo confirmes. Se aplica al instante.
        </p>
      </Section>

      <Section title="Atajos globales">
        <Field id="sc-toggle" label="Mostrar/ocultar ventana">
          <input id="sc-toggle" className={inputCls} value={toggleKey} onChange={(e) => setToggleKey(e.target.value)} />
          {shortcuts && <ShortcutBadge ok={shortcuts.toggleWindow} />}
        </Field>
        <Field id="sc-stop" label="Detener todo">
          <input id="sc-stop" className={inputCls} value={stopKey} onChange={(e) => setStopKey(e.target.value)} />
          {shortcuts && <ShortcutBadge ok={shortcuts.stopAll} />}
        </Field>
      </Section>

      {error && <div className="mb-2"><Alert>{error}</Alert></div>}
      {saved && <div className="mb-2"><Alert tone="green">Configuración guardada.</Alert></div>}
      <button type="button" className={btnPrimary} disabled={busy} onClick={() => void save()}>
        {busy ? 'Guardando…' : 'Guardar configuración'}
      </button>
    </div>
  );
}

function ShortcutBadge({ ok }: { ok: boolean }) {
  return (
    <p className="mt-0.5">
      <Badge tone={ok ? 'green' : 'red'}>{ok ? 'Registrado' : 'No registrado (puede estar en uso)'}</Badge>
    </p>
  );
}
