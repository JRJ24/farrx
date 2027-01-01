import type { AuditDecision, EgressEntry, RiskLevel } from '../shared/types';
import { isLocalProvider, providerName } from './providers';

export function formatKb(bytes: number): string {
  const kb = bytes / 1024;
  return kb >= 10 ? String(Math.round(kb)) : kb.toFixed(1).replace('.', ',');
}

/** What left the PC, and to whom (S11): the real provider and model, or "stays on this PC". */
export function formatEgress(e: Pick<EgressEntry, 'provider' | 'model' | 'textBytes' | 'imageCount'>): string {
  const imgs = e.imageCount === 1 ? '1 imagen' : `${e.imageCount} imágenes`;
  const verb = isLocalProvider(e.provider) ? 'Procesado en tu PC con' : 'Enviado a';
  return `${verb} ${providerName(e.provider)} (${e.model}): ${formatKb(e.textBytes)} KB de texto, ${imgs}`;
}

export function formatUsd(v: number): string {
  return `US$ ${v.toFixed(4).replace('.', ',')}`;
}

export function formatTime(ts: string): string {
  const d = new Date(ts);
  return Number.isNaN(d.getTime()) ? ts : d.toLocaleString('es');
}

const DECISIONS: Record<AuditDecision, string> = {
  allowed: 'Permitida',
  confirmed: 'Confirmada',
  rejected: 'Rechazada',
  denied: 'Denegada',
  'n/a': 'N/A',
};
export function decisionLabel(d: AuditDecision): string {
  return DECISIONS[d] ?? d;
}

const LEVELS: Record<RiskLevel, string> = {
  read: 'Lectura',
  modify: 'Modificar',
  dangerous: 'Peligroso',
  blocked: 'Bloqueado',
};
export function levelLabel(l: RiskLevel): string {
  return LEVELS[l] ?? l;
}
