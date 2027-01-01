import { useCallback, useEffect, useState } from 'react';
import { Alert, Badge, Section, btnPrimary, btnSecondary, inputCls } from '../components/ui';
import { ProgressBar, VoiceConsentDialog } from '../components/Dictation';
import { call, onUpdateProgress } from '../lib/api';
import { useVoiceModel } from '../lib/dictation';
import { formatMb } from '../lib/voice';
import { checkMessage, formatNotes, formatUpdateDate, progressMessage, updatePercent } from '../lib/updates';
import { diffSettings } from '../lib/validation';
import { PRICE_UNKNOWN_NOTICE, buildModelPrices, modelNames, priceNotice, providerChangePatch, testLines, validateBaseUrl } from '../lib/providers';
import type { LlmKeysStatus, LlmTestResult, ModelView, PriceView, ProviderPreset, Settings, ShortcutStatus, ThemeMode, UpdateInfo, UpdateProgress, UpdateStatus } from '../shared/types';

interface Props {
  settings: Settings;
  onSettings: (s: Settings) => void;
}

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
  const [provider, setProvider] = useState(settings.provider);
  const [model, setModel] = useState(settings.model);
  const [baseUrl, setBaseUrl] = useState(settings.baseUrl);
  const [priceIn, setPriceIn] = useState('');
  const [priceOut, setPriceOut] = useState('');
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

  const [presets, setPresets] = useState<ProviderPreset[]>([]);
  const [keys, setKeys] = useState<LlmKeysStatus | null>(null);
  const [models, setModels] = useState<ModelView[]>([]);
  const [modelsBusy, setModelsBusy] = useState(false);
  const [modelsError, setModelsError] = useState<string | null>(null);
  const [testing, setTesting] = useState(false);
  const [testResult, setTestResult] = useState<LlmTestResult | null>(null);
  const [testError, setTestError] = useState<string | null>(null);
  const [priceView, setPriceView] = useState<PriceView | null>(null);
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
      setPresets(await call('llm_providers'));
      setKeys(await call('llm_key_status'));
      setShortcuts(await call('app_shortcut_status'));
    } catch (e) {
      setKeyError(e instanceof Error ? e.message : String(e));
    }
  }, []);

  useEffect(() => {
    void refreshStatus();
  }, [refreshStatus]);

  useEffect(() => {
    setProvider(settings.provider);
    setModel(settings.model);
    setBaseUrl(settings.baseUrl);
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

  const preset = presets.find((p) => p.id === provider);
  const keyConfigured = keys?.configured[provider] === true;
  const usesKey = preset ? preset.needsKey || preset.id === 'custom' : true;
  const canList = !!preset && (!preset.needsKey || keyConfigured) && (provider !== 'custom' || validateBaseUrl(baseUrl) === null);
  const urlArg = provider === 'custom' ? { baseUrl: baseUrl.trim() } : {};

  // The price the spending limit would use for the typed model (and the user's saved price, if any).
  useEffect(() => {
    const name = model.trim();
    const saved = settings.modelPrices[name];
    setPriceIn(saved ? String(saved.inputPerMTok) : '');
    setPriceOut(saved ? String(saved.outputPerMTok) : '');
    if (!name || provider !== settings.provider) return setPriceView(null);
    let alive = true;
    call('llm_price', { provider, model: name }).then(
      (v) => alive && setPriceView(v),
      () => alive && setPriceView(null),
    );
    return () => {
      alive = false;
    };
  }, [provider, model, settings.provider, settings.modelPrices]);

  async function loadModels() {
    setModelsBusy(true);
    setModelsError(null);
    try {
      setModels(await call('llm_list_models', { provider, ...urlArg }));
    } catch (e) {
      setModels([]);
      setModelsError(e instanceof Error ? e.message : String(e));
    } finally {
      setModelsBusy(false);
    }
  }

  useEffect(() => {
    setModels([]);
    setModelsError(null);
    setTestResult(null);
    setTestError(null);
    if (canList && provider !== 'custom') void loadModels();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [provider, keyConfigured, preset?.id]);

  function changeProvider(id: string) {
    const patch = providerChangePatch(settings, id, presets);
    setProvider(patch.provider);
    setModel(patch.model);
    setBaseUrl(id === settings.provider ? settings.baseUrl : '');
  }

  async function testConnection() {
    setTesting(true);
    setTestResult(null);
    setTestError(null);
    try {
      setTestResult(await call('llm_test', { provider, model: model.trim(), ...urlArg }));
    } catch (e) {
      setTestError(e instanceof Error ? e.message : String(e));
    } finally {
      setTesting(false);
    }
  }

  async function saveKey() {
    if (!keyInput.trim()) return;
    setKeyBusy(true);
    setKeyError(null);
    try {
      setKeys(await call('llm_set_key', { provider, key: keyInput.trim() }));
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
      setKeys(await call('llm_clear_key', { provider }));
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
    if (provider === 'custom') {
      const urlError = validateBaseUrl(baseUrl);
      if (urlError) return setError(urlError);
    }
    const priced = buildModelPrices(settings.modelPrices, model.trim(), priceIn, priceOut);
    if (priced.error !== undefined) return setError(priced.error);
    const next: Settings = {
      ...settings,
      provider,
      baseUrl: provider === 'custom' ? baseUrl.trim() : '',
      modelPrices: priced.prices,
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

      <Section title="Modelo de IA">
        <p className="mb-2 text-xs text-zinc-500 dark:text-zinc-400">
          Farrx funciona con el proveedor de IA que elijas. Tus instrucciones y los resultados de las herramientas se envían a ese proveedor
          {preset?.local ? ' (este es local: no sale nada de tu PC)' : ''}; con Ollama o LM Studio todo se queda en tu PC.
        </p>
        <Field id="provider" label="Proveedor">
          <select id="provider" className={inputCls} value={provider} onChange={(e) => changeProvider(e.target.value)}>
            {presets.map((p) => (
              <option key={p.id} value={p.id}>{p.name}{p.local ? ' (local)' : ''}</option>
            ))}
          </select>
          {preset?.docsUrl && (
            <p className="mt-0.5 text-xs text-zinc-500 dark:text-zinc-400">
              {preset.needsKey ? 'Consigue tu clave en ' : 'Más información: '}
              <span className="select-all">{preset.docsUrl}</span>
            </p>
          )}
        </Field>
        {provider === 'custom' && (
          <Field id="base-url" label="URL base (compatible con OpenAI)" hint="https://… (http solo para localhost o 127.0.0.1). Sin usuario ni contraseña en la URL.">
            <input id="base-url" className={inputCls} spellCheck={false} value={baseUrl} onChange={(e) => setBaseUrl(e.target.value)} placeholder="https://api.ejemplo.com/v1" />
          </Field>
        )}
        {usesKey && (
          <>
            <p className="mb-1 flex flex-wrap items-center gap-2 text-xs">
              {keys ? (
                <>
                  <Badge tone={keyConfigured ? 'green' : preset?.needsKey ? 'amber' : 'blue'}>
                    {keyConfigured ? 'Clave configurada' : preset?.needsKey ? 'Sin clave' : 'Sin clave (opcional)'}
                  </Badge>
                  <Badge tone={keys.encryptionAvailable ? 'green' : 'red'}>
                    {keys.encryptionAvailable ? 'Cifrado del sistema disponible' : 'Cifrado del sistema no disponible'}
                  </Badge>
                </>
              ) : (
                'Cargando estado…'
              )}
            </p>
            <Field id="api-key" label={`Nueva clave de ${preset?.name ?? 'la IA'}${preset?.needsKey ? '' : ' (opcional)'}`} hint="Se guarda cifrada, una por proveedor, y nunca se vuelve a mostrar.">
              <input id="api-key" type="password" autoComplete="off" spellCheck={false} className={inputCls} value={keyInput} onChange={(e) => setKeyInput(e.target.value)} />
            </Field>
            <div className="mb-2 flex gap-2">
              <button type="button" className={btnPrimary} disabled={keyBusy || keyInput.trim() === ''} onClick={() => void saveKey()}>
                Guardar clave
              </button>
              <button type="button" className={btnSecondary} disabled={keyBusy || !keyConfigured} onClick={() => void clearKey()}>
                Borrar clave
              </button>
            </div>
            {keyError && <div className="mb-2"><Alert>{keyError}</Alert></div>}
          </>
        )}
        <Field id="model" label="Modelo" hint={modelsBusy ? 'Cargando modelos…' : models.length > 0 ? `${models.length} modelos disponibles; también puedes escribir uno.` : 'Escribe el nombre del modelo o carga la lista.'}>
          <input id="model" list="model-ids" className={inputCls} spellCheck={false} value={model} onChange={(e) => setModel(e.target.value)} />
          <datalist id="model-ids">{modelNames(models).map((m) => <option key={m} value={m} />)}</datalist>
        </Field>
        {modelsError && <div className="mb-2"><Alert tone="amber">{modelsError}</Alert></div>}
        <div className="mb-2 grid grid-cols-2 gap-2">
          <Field id="price-in" label="Precio de entrada (US$ por millón de tokens)">
            <input id="price-in" inputMode="decimal" className={inputCls} value={priceIn} onChange={(e) => setPriceIn(e.target.value)} placeholder={priceView ? String(priceView.inputPerMTok) : ''} />
          </Field>
          <Field id="price-out" label="Precio de salida (US$ por millón de tokens)">
            <input id="price-out" inputMode="decimal" className={inputCls} value={priceOut} onChange={(e) => setPriceOut(e.target.value)} placeholder={priceView ? String(priceView.outputPerMTok) : ''} />
          </Field>
        </div>
        <p className="mb-2 text-xs text-zinc-500 dark:text-zinc-400">
          El precio se usa para el límite de gasto por tarea. Déjalo vacío para usar el conocido; se guarda con «Guardar».
          {priceView?.source === 'local' && ' Los modelos locales cuestan 0.'}
        </p>
        {priceNotice(priceView) && <div className="mb-2"><Alert tone="amber">{PRICE_UNKNOWN_NOTICE}</Alert></div>}
        <div className="flex flex-wrap gap-2">
          <button type="button" className={btnSecondary} disabled={modelsBusy || !canList} onClick={() => void loadModels()}>
            Cargar modelos
          </button>
          <button type="button" className={btnSecondary} disabled={testing || model.trim() === '' || (!!preset?.needsKey && !keyConfigured)} onClick={() => void testConnection()}>
            {testing ? 'Probando…' : 'Probar conexión'}
          </button>
        </div>
        {testResult && (
          <div className="mt-2 text-xs" role="status">
            <p className="font-medium">{testResult.message}</p>
            <ul className="list-disc pl-4">
              {testLines(testResult).map((l) => <li key={l}>{l}</li>)}
            </ul>
          </div>
        )}
        {testError && <div className="mt-2"><Alert>{testError}</Alert></div>}
        <p className="mt-2 text-xs text-zinc-500 dark:text-zinc-400">Los cambios de proveedor, modelo y precios se aplican con «Guardar» (no se pueden cambiar mientras hay una tarea en curso).</p>
      </Section>

      <Section title="Agente">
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
