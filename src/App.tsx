import { useCallback, useEffect, useReducer, useState } from 'react';
import { ConfirmDialog } from './components/ConfirmDialog';
import { Header, type Screen } from './components/Header';
import { Alert, btnPrimary } from './components/ui';
import { call, onAgentEvent } from './lib/api';
import { chatReducer, initialChatState, isRunning } from './lib/chat-state';
import { resolveDark } from './lib/theme';
import { ActivityPage } from './pages/ActivityPage';
import { ChatPage } from './pages/ChatPage';
import { ConnectorsPage } from './pages/ConnectorsPage';
import { MemoryPage } from './pages/MemoryPage';
import { PermissionsPage } from './pages/PermissionsPage';
import { RoutinesPage } from './pages/RoutinesPage';
import { SettingsPage } from './pages/SettingsPage';
import type { Settings } from './shared/types';

export function App() {
  const [screen, setScreen] = useState<Screen>('chat');
  const [settings, setSettings] = useState<Settings | null>(null);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [chat, dispatch] = useReducer(chatReducer, initialChatState);
  const [systemDark, setSystemDark] = useState(() => window.matchMedia('(prefers-color-scheme: dark)').matches);

  const loadSettings = useCallback(async () => {
    setLoadError(null);
    try {
      setSettings(await call('settings_get'));
    } catch (e) {
      setLoadError(e instanceof Error ? e.message : String(e));
    }
  }, []);

  useEffect(() => {
    void loadSettings();
  }, [loadSettings]);

  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    onAgentEvent(dispatch).then(
      (fn) => {
        if (cancelled) fn();
        else unlisten = fn;
      },
      (e: unknown) => setLoadError(e instanceof Error ? e.message : String(e)),
    );
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  useEffect(() => {
    const mq = window.matchMedia('(prefers-color-scheme: dark)');
    const onChange = (e: MediaQueryListEvent) => setSystemDark(e.matches);
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, []);

  const theme = settings?.theme ?? 'system';
  useEffect(() => {
    document.documentElement.classList.toggle('dark', resolveDark(theme, systemDark));
  }, [theme, systemDark]);

  const request = chat.confirmQueue[0];

  return (
    <div className="flex h-full min-w-[380px] flex-col bg-white text-zinc-900 dark:bg-zinc-900 dark:text-zinc-100">
      <Header
        screen={screen}
        onScreen={setScreen}
        running={isRunning(chat)}
        stopShortcut={settings?.shortcuts.stopAll ?? null}
      />
      <main className="min-h-0 flex-1">
        {!settings ? (
          <div className="p-4">
            {loadError ? (
              <div className="space-y-2">
                <Alert>{loadError}</Alert>
                <button type="button" className={btnPrimary} onClick={() => void loadSettings()}>
                  Reintentar
                </button>
              </div>
            ) : (
              <p role="status">Cargando…</p>
            )}
          </div>
        ) : (
          <>
            <div className="h-full" hidden={screen !== 'chat'}>
              <ChatPage chat={chat} dispatch={dispatch} active={screen === 'chat'} onNavigate={setScreen} />
            </div>
            {screen === 'activity' && <ActivityPage />}
            {screen === 'routines' && <RoutinesPage />}
            {screen === 'memory' && <MemoryPage />}
            {screen === 'permissions' && <PermissionsPage settings={settings} onSettings={setSettings} />}
            {screen === 'connectors' && <ConnectorsPage />}
            {screen === 'settings' && <SettingsPage settings={settings} onSettings={setSettings} />}
          </>
        )}
      </main>
      {request && (
        <ConfirmDialog
          request={request}
          onAnswered={(id, approved) => dispatch({ type: 'confirm-resolved', id, approved })}
        />
      )}
    </div>
  );
}
