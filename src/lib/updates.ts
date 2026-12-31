/** Pure helpers of the update screen (S27): messages and progress. No Tauri calls here. */
import type { UpdateInfo, UpdateProgress } from '../shared/types';

/** Notes longer than this are cut in the UI (the full text lives on the GitHub release). */
export const MAX_NOTES_CHARS = 600;

/** 0..100, or null when the size is unknown (the bar then stays indeterminate). */
export function updatePercent(received: number, total: number | null): number | null {
  if (total === null || !Number.isFinite(total) || total <= 0) return null;
  const pct = Math.round((Math.max(0, received) / total) * 100);
  return Math.min(100, pct);
}

/** Message under the check button. */
export function checkMessage(info: UpdateInfo, currentVersion: string): string {
  if (!info.available || !info.version) return `Farrx está al día (versión ${currentVersion}).`;
  return `Hay una versión nueva: ${info.version} (tienes la ${currentVersion}).`;
}

/** Text of the install progress. */
export function progressMessage(p: UpdateProgress): string {
  if (p.phase === 'done') return 'Actualización instalada. Farrx se reiniciará.';
  if (p.phase === 'installing') return 'Instalando la actualización… Farrx se reiniciará al terminar.';
  const pct = updatePercent(p.received, p.total);
  return pct === null ? 'Descargando la actualización…' : `Descargando la actualización… ${pct}%`;
}

/** Release notes ready to show: trimmed and capped. */
export function formatNotes(notes: string | null): string | null {
  const t = notes?.trim();
  if (!t) return null;
  return t.length > MAX_NOTES_CHARS ? `${t.slice(0, MAX_NOTES_CHARS).trimEnd()}…` : t;
}

/** `2026-01-31 10:00:00.0 +00:00:00` or ISO → `31/01/2026`; the raw text when it cannot be read. */
export function formatUpdateDate(date: string | null): string | null {
  if (!date) return null;
  const m = /^(\d{4})-(\d{2})-(\d{2})/.exec(date.trim());
  return m ? `${m[3]}/${m[2]}/${m[1]}` : date;
}
