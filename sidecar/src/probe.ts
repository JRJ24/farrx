// session_probe: decides whether the dedicated profile is signed in to a service (S19, S29).
// It only reads booleans about the page; it never returns page text, cookies or identifiers (S9).

export type ProbeKind = 'google' | 'asana' | 'whatsapp' | 'custom';
export const PROBE_KINDS: readonly ProbeKind[] = ['google', 'asana', 'whatsapp', 'custom'];

export interface Signals {
  /** From the page scan: captcha, 2-step verification, or a visible password field. */
  challenge: 'captcha' | '2fa' | 'login' | null;
  /** A visible email / identifier sign-in input. */
  emailForm: boolean;
  /** WhatsApp Web link-a-device landing (QR). */
  qr: boolean;
  /** WhatsApp Web chat list. */
  chatList: boolean;
}

export interface ProbeResult { finalUrl: string; loggedIn: boolean | null; reason: string }

/** Only this path part of a URL is ever reported: no query (may hold tokens) and no fragment. */
export function safeUrl(raw: string): string {
  try { const u = new URL(raw); return u.origin === 'null' ? u.protocol : u.origin + u.pathname; } catch { return ''; }
}

const LOGIN_PATH = /(^|[/_-])(login|log-in|signin|sign-in|auth)([/_.-]|$)/i;

/**
 * Pure decision. HEURISTIC: a site can sign in on a URL we do not recognise, so "custom" only
 * detects a visible password field or a login-like path; everything else counts as connected.
 */
export function classify(kind: ProbeKind, finalUrl: string, s: Signals): ProbeResult {
  let host = '', pathname = '';
  try { const u = new URL(finalUrl); host = u.hostname.toLowerCase(); pathname = u.pathname; } catch { /* keep empty */ }
  const out = (loggedIn: boolean | null, reason: string): ProbeResult => ({ finalUrl: safeUrl(finalUrl), loggedIn, reason });

  if (s.challenge === 'captcha') return out(null, 'Hay una verificación (captcha) pendiente: abre la sesión y complétala tú.');
  if (s.challenge === '2fa') return out(null, 'Hay una verificación en dos pasos pendiente: abre la sesión y complétala tú.');

  switch (kind) {
    case 'google':
      if (host === 'accounts.google.com') return out(false, 'Google pide iniciar sesión.');
      if (s.challenge === 'login' || s.emailForm) return out(false, 'Se muestra el formulario de inicio de sesión.');
      return out(true, 'Sesión activa.');
    case 'asana':
      if (host === 'accounts.google.com' || /^\/-\/login(\/|$)/.test(pathname) || /^\/login(\/|$)/.test(pathname)) return out(false, 'Asana pide iniciar sesión.');
      if (s.challenge === 'login' || s.emailForm) return out(false, 'Se muestra el formulario de inicio de sesión.');
      return out(true, 'Sesión activa.');
    case 'whatsapp':
      if (s.qr) return out(false, 'WhatsApp Web muestra el código QR: escanéalo con tu teléfono.');
      if (s.chatList) return out(true, 'Lista de chats visible.');
      return out(null, 'WhatsApp Web no terminó de cargar; inténtalo de nuevo.');
    case 'custom':
      if (s.challenge === 'login') return out(false, 'Se muestra un campo de contraseña.');
      if (LOGIN_PATH.test(pathname)) return out(false, 'La dirección parece una página de inicio de sesión.');
      return out(true, 'No se detecta una página de inicio de sesión (comprobación aproximada).');
  }
}

/** Runs INSIDE the page (serialized by Playwright): self-contained, returns booleans only. */
export function collectSignals(): { emailForm: boolean; qr: boolean; chatList: boolean } {
  const visible = (el: Element): boolean => {
    const st = getComputedStyle(el);
    if (st.display === 'none' || st.visibility !== 'visible' || parseFloat(st.opacity) < 0.01) return false;
    const r = el.getBoundingClientRect();
    return r.width > 0 && r.height > 0;
  };
  const any = (sel: string) => Array.from(document.querySelectorAll(sel)).some(visible);
  const emailForm = any('input[type="email"], input[name="identifier"], input#identifierId, input[autocomplete="username"]');
  const text = (document.body?.innerText ?? '').slice(0, 20000);
  const qr = /escanea el c[oó]digo|scan (this|the) qr|use whatsapp on your computer|usa whatsapp en tu (computadora|ordenador)|vincular (un )?dispositivo|link a device/i.test(text)
    || any('canvas[aria-label*="QR" i], [data-ref] canvas, [data-testid="qrcode"]');
  const chatList = any('#pane-side, [data-testid="chat-list"], [aria-label="Chat list" i], [aria-label="Lista de chats" i]');
  return { emailForm, qr, chatList };
}
