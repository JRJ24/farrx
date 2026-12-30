import type {
  ConnectorEnvInput,
  ConnectorInput,
  ConnectorKind,
  ConnectorToolView,
  ConnectorView,
  RiskLevel,
} from '../shared/types';

/** Form state of the add/edit connector screen. Never holds a secret value. */
export interface ConnectorForm {
  id?: string;
  name: string;
  kind: ConnectorKind;
  command: string;
  /** One argument per line. */
  argsText: string;
  env: ConnectorEnvInput[];
  url: string;
  enabled: boolean;
}

export const LEVELS: readonly RiskLevel[] = ['read', 'modify', 'dangerous', 'blocked'];

const LEVEL_LABELS: Record<RiskLevel, string> = {
  read: 'Leer (automático)',
  modify: 'Modificar (según tu configuración)',
  dangerous: 'Preguntar siempre',
  blocked: 'Bloqueada',
};

export function levelLabel(level: RiskLevel): string {
  return LEVEL_LABELS[level];
}

/**
 * What the server's annotations SUGGEST. The server is untrusted: this is only shown next to
 * the selector, it is never applied. Contradictory claims fall back to "ask every time".
 */
export function suggestedLevel(t: ConnectorToolView): RiskLevel | null {
  if (t.readOnlyHint === true && t.destructiveHint === true) return 'dangerous';
  if (t.readOnlyHint === true) return 'read';
  if (t.destructiveHint === true) return 'dangerous';
  if (t.readOnlyHint === false && t.destructiveHint === false) return 'modify';
  return null;
}

export function hintBadges(t: ConnectorToolView): string[] {
  const out: string[] = [];
  if (t.readOnlyHint === true) out.push('El servidor dice: solo lectura');
  if (t.destructiveHint === true) out.push('El servidor dice: puede destruir datos');
  if (t.openWorldHint === true) out.push('El servidor dice: accede a servicios externos');
  return out;
}

export function parseLines(text: string): string[] {
  return text
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter((l) => l !== '');
}

export function emptyForm(kind: ConnectorKind): ConnectorForm {
  return { name: '', kind, command: '', argsText: '', env: [], url: '', enabled: true };
}

export function formFromView(v: ConnectorView): ConnectorForm {
  return {
    id: v.id,
    name: v.name,
    kind: v.kind,
    command: v.command ?? '',
    argsText: v.args.join('\n'),
    env: v.env.map((e) => ({ name: e.name, value: e.secret ? '' : e.value, secret: e.secret })),
    url: v.url ?? '',
    enabled: v.enabled,
  };
}

/** Builds the payload for `connectors_save`. Secret values are always dropped. */
export function formToInput(f: ConnectorForm): ConnectorInput {
  const base = { name: f.name.trim(), kind: f.kind, enabled: f.enabled, ...(f.id ? { id: f.id } : {}) };
  if (f.kind === 'http') return { ...base, url: f.url.trim(), args: [], env: [] };
  return {
    ...base,
    command: f.command.trim(),
    args: parseLines(f.argsText),
    env: f.env.map((e) => ({ name: e.name.trim(), value: e.secret ? '' : e.value, secret: e.secret })),
  };
}

const BARE_COMMANDS = ['npx', 'node', 'uvx', 'python'];
const SHELL_META = /[&|<>^%!";`]/;
const CONTROL = /[\u0000-\u001f\u007f]/;
const ENV_NAME = /^[A-Za-z_][A-Za-z0-9_]{0,63}$/;
const RESERVED_ENV = ['PATH', 'PATHEXT', 'COMSPEC', 'SYSTEMROOT', 'WINDIR', 'NODE_OPTIONS'];

function commandError(raw: string): string | null {
  const c = raw.trim();
  if (c === '') return 'Indica el programa que se ejecutará.';
  if (CONTROL.test(c) || SHELL_META.test(c)) {
    return 'El comando no puede contener & | < > ^ % ! " ; ni comillas. Indica solo la ruta del programa; los argumentos van aparte.';
  }
  if (!/[\\/:]/.test(c)) {
    return BARE_COMMANDS.includes(c.toLowerCase())
      ? null
      : 'Indica la ruta completa del programa (p. ej. C:\\Program Files\\nodejs\\node.exe) o usa npx, node, uvx o python.';
  }
  if (!/^[A-Za-z]:\\[^\\]/.test(c)) return 'La ruta debe ser absoluta, como C:\\Programas\\servidor.exe.';
  if (c.includes('/') || c.split('\\').some((p) => p === '..' || p === '.')) return 'La ruta no puede contener «..», «.» ni «/».';
  if (!/\.(exe|cmd|bat)$/i.test(c)) return 'El programa debe ser un archivo .exe, .cmd o .bat.';
  return null;
}

function urlError(raw: string): string | null {
  let u: URL;
  try {
    u = new URL(raw.trim());
  } catch {
    return 'La dirección no es una URL válida.';
  }
  if (u.protocol !== 'https:') return 'Solo se admiten direcciones https://.';
  if (u.username !== '' || u.password !== '') return 'La dirección no puede incluir usuario ni contraseña.';
  return null;
}

/** Early, friendly check; Rust validates everything again. Returns a Spanish message or null. */
export function validateForm(f: ConnectorForm): string | null {
  const name = f.name.trim();
  if (name === '' || name.length > 40) return 'El nombre debe tener entre 1 y 40 caracteres.';
  if (f.kind === 'http') return urlError(f.url);
  const cmd = commandError(f.command);
  if (cmd) return cmd;
  const seen = new Set<string>();
  for (const e of f.env) {
    const n = e.name.trim();
    if (!ENV_NAME.test(n)) return `Nombre de variable no válido: «${n}» (letras, números y _).`;
    if (RESERVED_ENV.includes(n.toUpperCase())) return `La variable «${n}» está reservada.`;
    if (seen.has(n.toUpperCase())) return `La variable «${n}» está repetida.`;
    seen.add(n.toUpperCase());
  }
  return null;
}
