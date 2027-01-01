import type { Tone } from '../components/ui';
import type { WebAccountInput, WebAccountKind, WebAccountStatus, WebAccountView } from '../shared/types';
import { DOMAIN_RE } from './validation';

/** Same four labels for every account: "Conectado", "Sin sesión", "No verificado", "No se pudo verificar: <motivo>". */
export function statusLabel(a: Pick<WebAccountView, 'status' | 'detail'>): string {
  switch (a.status) {
    case 'connected':
      return 'Conectado';
    case 'no_session':
      return 'Sin sesión';
    case 'error':
      return a.detail ? `No se pudo verificar: ${a.detail}` : 'No se pudo verificar';
    default:
      return 'No verificado';
  }
}

export function statusTone(s: WebAccountStatus): Tone {
  return { connected: 'green', no_session: 'amber', error: 'red', unverified: 'gray' }[s] as Tone;
}

export function formatChecked(iso: string | null): string {
  if (!iso) return 'Sin comprobar';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return 'Sin comprobar';
  return `Comprobado ${d.toLocaleString('es-ES', { dateStyle: 'short', timeStyle: 'short' })}`;
}

export function allowedLabel(a: Pick<WebAccountView, 'allowed' | 'allowedReadOnly'>): string {
  if (!a.allowed) return 'Farrx aún no puede usar este servicio';
  return a.allowedReadOnly ? 'Farrx puede usarlo: solo lectura' : 'Farrx puede usarlo: lectura y escritura';
}

/** Extra explanation under the card, when the service needs one. */
export function sessionNote(a: { kind: WebAccountKind }): string | null {
  switch (a.kind) {
    case 'gmail':
      return 'Gmail y Google Drive comparten la sesión de Google: si ya iniciaste en uno, el otro suele quedar conectado (pulsa Verificar).';
    case 'drive':
      return 'Comparte la sesión de Google con Gmail: si ya iniciaste en Gmail, suele quedar conectado (pulsa Verificar).';
    case 'whatsapp':
      return 'Se inicia escaneando un código QR con tu teléfono (WhatsApp → Dispositivos vinculados). Farrx solo puede leer.';
    default:
      return null;
  }
}

export interface SiteForm {
  name: string;
  url: string;
  readOnly: boolean;
}

export const emptySiteForm = (): SiteForm => ({ name: '', url: '', readOnly: true });

/** Mirrors the checks of the Rust core (which has the last word, including the purchase guard). */
export function validateSiteForm(f: SiteForm): string | null {
  const name = f.name.trim();
  if (name.length < 1 || name.length > 60) return 'El nombre debe tener entre 1 y 60 caracteres.';
  const raw = f.url.trim();
  if (raw.length > 2000) return 'La dirección es demasiado larga (máximo 2000 caracteres).';
  let u: URL;
  try {
    u = new URL(raw);
  } catch {
    return 'La dirección no es válida.';
  }
  if (u.protocol !== 'https:') return 'La dirección debe empezar por https://.';
  if (u.username || u.password) return 'La dirección no puede incluir usuario ni contraseña.';
  if (!DOMAIN_RE.test(u.hostname.replace(/\.$/, '').toLowerCase())) {
    return 'La dirección debe tener un dominio válido (ej.: https://miempresa.com/).';
  }
  return null;
}

export function siteFormToInput(f: SiteForm): WebAccountInput {
  return { name: f.name.trim(), url: f.url.trim(), readOnly: f.readOnly };
}
