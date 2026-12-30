import type { Settings } from '../shared/types';

export const DOMAIN_RE = /^(?!-)[a-z0-9-]+(\.[a-z0-9-]+)+$/;

/** Trims and lowercases; returns null when not a valid host. */
export function normalizeDomain(input: string): string | null {
  const d = input.trim().toLowerCase();
  return DOMAIN_RE.test(d) ? d : null;
}

/** Only the keys whose value changed (deep compare), for settings_update. */
export function diffSettings(base: Settings, next: Settings): Partial<Settings> {
  const patch: Record<string, unknown> = {};
  for (const key of Object.keys(next) as (keyof Settings)[]) {
    if (JSON.stringify(base[key]) !== JSON.stringify(next[key])) patch[key] = next[key];
  }
  return patch as Partial<Settings>;
}
