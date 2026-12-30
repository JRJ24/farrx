import { useState } from 'react';
import { call } from '../lib/api';
import { btnDanger } from './ui';

export type Screen = 'chat' | 'activity' | 'routines' | 'memory' | 'permissions' | 'connectors' | 'settings';

const TABS: { id: Screen; label: string; icon: string }[] = [
  { id: 'chat', label: 'Chat', icon: 'M4 5h16v11H9l-5 4z' },
  { id: 'activity', label: 'Actividad', icon: 'M3 12h4l3-8 4 16 3-8h4' },
  { id: 'routines', label: 'Rutinas', icon: 'M12 7v5l3 2M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18z' },
  { id: 'memory', label: 'Memoria', icon: 'M9 4a3 3 0 0 0-3 3v1a3 3 0 0 0-2 5 3 3 0 0 0 3 4 3 3 0 0 0 5 1V5a2 2 0 0 0-3-1zm6 0a3 3 0 0 1 3 3v1a3 3 0 0 1 2 5 3 3 0 0 1-3 4 3 3 0 0 1-5 1V5a2 2 0 0 1 3-1z' },
  { id: 'permissions', label: 'Permisos', icon: 'M12 3l8 3v6c0 5-3.5 8-8 9-4.5-1-8-4-8-9V6z' },
  { id: 'connectors', label: 'Conectores', icon: 'M9 7V3m6 4V3M7 7h10v4a5 5 0 0 1-10 0zM12 16v5' },
  { id: 'settings', label: 'Configuración', icon: 'M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12M20 18h0M14 4v4M8 10v4M16 16v4' },
];

interface Props {
  screen: Screen;
  onScreen: (s: Screen) => void;
  running: boolean;
  stopShortcut: string | null;
}

export function Header({ screen, onScreen, running, stopShortcut }: Props) {
  const [error, setError] = useState<string | null>(null);

  async function stop() {
    setError(null);
    try {
      await call('agent_stop');
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }

  return (
    <header className="border-b border-zinc-200 dark:border-zinc-700">
      <div className="flex min-h-9 items-center justify-between gap-2 px-3 pt-1.5">
        <span className="text-sm font-semibold">Farrx</span>
        {running && (
          <div className="flex items-center gap-2">
            {stopShortcut && <span className="text-xs text-zinc-500 dark:text-zinc-400">Atajo: {stopShortcut}</span>}
            <button type="button" className={btnDanger} onClick={() => void stop()}>
              Detener
            </button>
          </div>
        )}
      </div>
      {error && (
        <p role="alert" className="px-3 text-xs text-red-600 dark:text-red-400">
          No se pudo detener: {error}
        </p>
      )}
      <nav aria-label="Pantallas" className="flex px-1">
        {TABS.map((t) => {
          const active = t.id === screen;
          return (
            <button
              key={t.id}
              type="button"
              aria-current={active ? 'page' : undefined}
              onClick={() => onScreen(t.id)}
              className={`flex flex-1 flex-col items-center gap-0.5 border-b-2 px-1 py-1.5 text-[11px] focus-visible:outline-2 focus-visible:outline-blue-500 ${
                active
                  ? 'border-blue-600 font-semibold text-blue-700 dark:border-blue-400 dark:text-blue-300'
                  : 'border-transparent text-zinc-600 hover:text-zinc-900 dark:text-zinc-400 dark:hover:text-zinc-100'
              }`}
            >
              <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
                <path d={t.icon} />
              </svg>
              {t.label}
            </button>
          );
        })}
      </nav>
    </header>
  );
}
