import type { Settings } from './types';

export const DEFAULT_MODEL = 'claude-sonnet-5-6';

/** Defaults are restrictive: nothing is allowed until the user adds it. */
export function defaultSettings(): Settings {
  return {
    provider: 'anthropic',
    model: DEFAULT_MODEL,
    baseUrl: '',
    modelPrices: {},
    maxSteps: 40,
    maxCostUsd: 1,
    modifyMode: 'confirm',
    allowedFolders: [],
    allowedApps: [],
    allowedDomains: [],
    blockedDomains: [],
    theme: 'system',
    confirmScreenshots: true,
    shortcuts: { toggleWindow: 'Control+Alt+Space', stopAll: 'Control+Alt+X' },
    startWithWindows: true,
    voiceAutoSend: false,
    voiceShortcut: 'Control+Alt+V',
  };
}
