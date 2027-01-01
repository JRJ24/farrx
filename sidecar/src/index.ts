import fs from 'node:fs';
import path from 'node:path';
import crypto from 'node:crypto';
import readline from 'node:readline';
import { chromium, type BrowserContext, type Page, type Locator } from 'playwright';
import { scan, type ScanResult, type ElementInfo } from './pagescan.js';
import { classify, collectSignals, PROBE_KINDS, safeUrl, type ProbeKind } from './probe.js';

const VERSION = 1;
type Code = 'bad_request' | 'not_found' | 'forbidden' | 'timeout' | 'navigation_failed' | 'browser_closed' | 'internal';
class ProtoError extends Error { constructor(public code: Code, message: string) { super(message); } }
type Params = Record<string, unknown>;

const log = (...a: unknown[]) => process.stderr.write(a.map(String).join(' ') + '\n');
const send = (o: unknown) => process.stdout.write(JSON.stringify(o) + '\n');

function parseArgs(argv: string[]) {
  let profile = '', downloads = '', headless = false, offscreen = false;
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === '--profile') profile = argv[++i] ?? '';
    else if (argv[i] === '--downloads') downloads = argv[++i] ?? '';
    else if (argv[i] === '--headless') headless = true;
    else if (argv[i] === '--offscreen') offscreen = true;
  }
  if (!profile || !downloads) { log('uso: --profile <dir> --downloads <dir> [--headless] [--offscreen]'); process.exit(2); }
  return { profile: path.resolve(profile), downloads: path.resolve(downloads), headless, offscreen };
}

const args = parseArgs(process.argv.slice(2));
let ctx: BrowserContext;
let active: Page;
let closing = false;
let browserDead = false;
const pending = new Set<unknown>();

function fail(code: Code, message: string): never { throw new ProtoError(code, message); }
function str(p: Params, k: string, max = 4096): string {
  const v = p[k];
  if (typeof v !== 'string' || v.length > max) fail('bad_request', `Parámetro "${k}" inválido.`);
  return v;
}
function mapError(e: unknown): ProtoError {
  if (e instanceof ProtoError) return e;
  const m = e instanceof Error ? e.message : String(e);
  if (browserDead || /Target (page, context or browser )?has been closed|browser has been closed|Browser closed/i.test(m)) return new ProtoError('browser_closed', 'El navegador se cerró.');
  if (e instanceof Error && e.name === 'TimeoutError') return new ProtoError('timeout', 'Se agotó el tiempo de espera.');
  return new ProtoError('internal', `Error interno: ${m.split('\n')[0]}`);
}

/** Did Edge refuse to start because another instance holds the profile? (exit code 21) */
export function isProfileLocked(message: string): boolean {
  return /exitCode=21\b/.test(message);
}

async function ensurePage(): Promise<Page> {
  if (browserDead) fail('browser_closed', 'El navegador se cerró.');
  const pages = ctx.pages();
  if (!active || active.isClosed()) active = pages[pages.length - 1] ?? (await ctx.newPage());
  for (const p of ctx.pages()) if (p !== active) await p.close().catch(() => {});
  return active;
}

async function settle(): Promise<void> {
  await new Promise((r) => setTimeout(r, 250)); // let popups / navigations start
  if (active && !active.isClosed()) await active.waitForLoadState('domcontentloaded', { timeout: 8000 }).catch(() => {});
}

async function runScan(opts: { snapshot?: boolean; maxChars?: number; ref?: string | null }): Promise<ScanResult> {
  let last: unknown;
  for (let i = 0; i < 4; i++) {
    const page = await ensurePage();
    try {
      return await page.evaluate(scan, { snapshot: !!opts.snapshot, maxChars: opts.maxChars ?? 0, ref: opts.ref ?? null });
    } catch (e) { // navigation in flight destroys the execution context
      last = e;
      await page.waitForLoadState('domcontentloaded', { timeout: 5000 }).catch(() => {});
    }
  }
  throw last;
}

async function pageInfo(scanRes?: ScanResult) {
  const s = scanRes ?? (await runScan({}).catch(() => null));
  const page = await ensurePage();
  const title = await page.title().catch(() => '');
  return { url: page.url(), title, challenge: s?.challenge ?? null };
}

function refOf(p: Params): string {
  const r = p['ref'];
  if (typeof r !== 'string' || !/^e\d{1,9}$/.test(r)) fail('not_found', 'Elemento no encontrado; haz una nueva lectura de la página.');
  return r;
}
async function locate(ref: string): Promise<{ loc: Locator; info: ElementInfo }> {
  const s = await runScan({ ref });
  if (!s.described) fail('not_found', 'Elemento no encontrado o desactualizado; haz una nueva lectura de la página.');
  return { loc: (await ensurePage()).locator(`[data-farrx-ref="${ref}"]`).first(), info: s.described };
}

function sanitizeName(n: string): string {
  const base = n.replace(/[\\/:*?"<>|\x00-\x1f]/g, '_').replace(/^\.+/, '_').slice(-100) || 'descarga';
  return `${Date.now()}-${crypto.randomBytes(3).toString('hex')}-${base}`;
}

const handlers: Record<string, (p: Params) => Promise<unknown>> = {
  async ping() { return { version: VERSION }; },

  async open(p) {
    const raw = str(p, 'url', 8192);
    let u: URL;
    try { u = new URL(raw); } catch { fail('bad_request', 'URL inválida.'); }
    if (u.protocol !== 'http:' && u.protocol !== 'https:') fail('forbidden', 'Solo se permiten URLs http o https.');
    const page = await ensurePage();
    try { await page.goto(u.href, { waitUntil: 'domcontentloaded', timeout: 30000 }); }
    catch (e) {
      if (e instanceof Error && e.name === 'TimeoutError') fail('timeout', 'La página tardó demasiado en cargar.');
      const err = mapError(e);
      if (err.code === 'browser_closed') throw err;
      fail('navigation_failed', `No se pudo abrir la página: ${(e instanceof Error ? e.message : String(e)).split('\n')[0]}`);
    }
    return { page: await pageInfo() };
  },

  async snapshot(p) {
    let max = 20000;
    if (p['maxChars'] !== undefined) {
      const m = p['maxChars'];
      if (typeof m !== 'number' || !Number.isInteger(m) || m < 1 || m > 60000) fail('bad_request', 'maxChars inválido (1..60000).');
      max = m;
    }
    const s = await runScan({ snapshot: true, maxChars: max });
    const elements = s.elements.map(({ ref, role, name, tag, type, href, isPassword, isOtp, disabled, inForm, inListRow, isEditable }) => ({ ref, role, name, tag, type, href, isPassword, isOtp, disabled, inForm, inListRow, isEditable }));
    return { page: await pageInfo(s), text: s.text, truncated: s.truncated, elements };
  },

  async describe(p) {
    const { info } = await locate(refOf(p));
    const { isHidden: _h, disabled: _d, ...d } = info;
    return { ...d, page: await pageInfo() };
  },

  async click(p) {
    const { loc } = await locate(refOf(p));
    await loc.click({ timeout: 15000 });
    await settle();
    return { page: await pageInfo() };
  },

  async fill(p) {
    const ref = refOf(p);
    const text = str(p, 'text', 10000);
    const { loc, info } = await locate(ref);
    if (info.isPassword) fail('forbidden', 'No se pueden llenar campos de contraseña.');
    if (info.isOtp) fail('forbidden', 'No se pueden llenar códigos de verificación (2FA).');
    if (info.isHidden) fail('forbidden', 'No se pueden llenar campos ocultos.');
    await loc.fill(text, { timeout: 10000 });
    return { page: await pageInfo() };
  },

  async select(p) {
    const { loc, info } = await locate(refOf(p));
    const value = str(p, 'value', 1000);
    if (info.tag !== 'select') fail('bad_request', 'El elemento no es una lista desplegable.');
    await loc.selectOption([{ value }, { label: value }], { timeout: 10000 });
    return { page: await pageInfo() };
  },

  async press(p) {
    const key = p['key'];
    if (typeof key !== 'string' || !['Enter', 'Tab', 'Escape', 'ArrowDown', 'ArrowUp'].includes(key)) fail('bad_request', 'Tecla no permitida.');
    if (p['ref'] !== undefined) { const { loc } = await locate(refOf(p)); await loc.press(key, { timeout: 10000 }); }
    else await (await ensurePage()).keyboard.press(key);
    await settle();
    return { page: await pageInfo() };
  },

  async download(p) {
    const { loc } = await locate(refOf(p));
    const page = await ensurePage();
    const waiting = page.waitForEvent('download', { timeout: 60000 });
    waiting.catch(() => {});
    await loc.click({ timeout: 15000, noWaitAfter: true });
    const dl = await waiting;
    const suggestedName = dl.suggestedFilename();
    const file = path.join(args.downloads, sanitizeName(suggestedName));
    await dl.saveAs(file);
    const failure = await dl.failure();
    if (failure) fail('internal', `La descarga falló: ${failure}`);
    return { file, suggestedName, size: fs.statSync(file).size, page: await pageInfo() };
  },

  /** Safety net for the Rust core: leave whatever page is active and show about:blank. */
  async blank() {
    const page = await ensurePage();
    try { await page.goto('about:blank', { waitUntil: 'domcontentloaded', timeout: 10000 }); }
    catch (e) { if (mapError(e).code === 'browser_closed') throw mapError(e); fail('navigation_failed', 'No se pudo volver a una página en blanco.'); }
    return { page: await pageInfo() };
  },

  /**
   * Is the dedicated profile signed in to `url`? One navigation to that URL (plus whatever it
   * redirects to) and nothing else. Returns only {finalUrl (no query/fragment), loggedIn, reason}:
   * never cookies, page text or account identifiers (S9). Captcha/2FA are reported, never solved (S21).
   */
  async session_probe(p) {
    const raw = str(p, 'url', 8192);
    let u: URL;
    try { u = new URL(raw); } catch { fail('bad_request', 'URL inválida.'); }
    if (u.protocol !== 'http:' && u.protocol !== 'https:') fail('forbidden', 'Solo se permiten URLs http o https.');
    const kind = p['kind'];
    if (typeof kind !== 'string' || !(PROBE_KINDS as readonly string[]).includes(kind)) fail('bad_request', 'Parámetro "kind" inválido.');
    let waitMs = 15000;
    if (p['waitMs'] !== undefined) {
      const w = p['waitMs'];
      if (typeof w !== 'number' || !Number.isInteger(w) || w < 0 || w > 30000) fail('bad_request', 'waitMs inválido (0..30000).');
      waitMs = w;
    }
    const page = await ensurePage();
    try { await page.goto(u.href, { waitUntil: 'domcontentloaded', timeout: 30000 }); }
    catch (e) {
      const err = mapError(e);
      if (err.code === 'browser_closed') throw err;
      const why = e instanceof Error && e.name === 'TimeoutError' ? 'La página tardó demasiado en cargar.' : 'No se pudo abrir la página.';
      return { finalUrl: safeUrl(u.href), loggedIn: null, reason: why };
    }
    // Client-side redirects and SPA rendering (WhatsApp) need a moment; wait for a decisive signal.
    const deadline = Date.now() + waitMs;
    for (;;) {
      await new Promise((r) => setTimeout(r, 300));
      await page.waitForLoadState('domcontentloaded', { timeout: 5000 }).catch(() => {});
      let sig: { emailForm: boolean; qr: boolean; chatList: boolean } | null = null;
      let challenge: 'captcha' | '2fa' | 'login' | null = null;
      try {
        sig = await page.evaluate(collectSignals);
        challenge = (await runScan({})).challenge;
      } catch { sig = null; }
      const decisive = sig !== null && (kind !== 'whatsapp' || sig.qr || sig.chatList);
      if (decisive || Date.now() >= deadline) {
        const s = sig ?? { emailForm: false, qr: false, chatList: false };
        return classify(kind as ProbeKind, page.url(), { challenge, ...s });
      }
    }
  },

  async focus_window() { await (await ensurePage()).bringToFront(); return {}; },

  async close() { closing = true; await ctx.close().catch(() => {}); return {}; },
};

async function handle(line: string): Promise<void> {
  let req: { id?: unknown; method?: unknown; params?: unknown };
  try { req = JSON.parse(line); } catch { send({ id: null, ok: false, error: { code: 'bad_request', message: 'JSON inválido.' } }); return; }
  if (typeof req !== 'object' || req === null || Array.isArray(req)) { send({ id: null, ok: false, error: { code: 'bad_request', message: 'La petición debe ser un objeto.' } }); return; }
  const id = typeof req.id === 'number' || typeof req.id === 'string' ? req.id : null;
  const reply = (o: object) => { if (pending.delete(id) || id === null) send({ id, ...o }); };
  const fn = typeof req.method === 'string' && Object.hasOwn(handlers, req.method) ? handlers[req.method] : undefined;
  const params = req.params ?? {};
  if (id === null || !fn || typeof params !== 'object' || Array.isArray(params)) {
    reply({ ok: false, error: { code: 'bad_request', message: id === null ? 'Falta "id".' : !fn ? 'Método desconocido.' : 'Parámetros inválidos.' } });
    return;
  }
  try { reply({ ok: true, result: await fn(params as Params) }); }
  catch (e) { const pe = mapError(e); log('error', req.method, pe.code, pe.message); reply({ ok: false, error: { code: pe.code, message: pe.message } }); }
}

async function main() {
  fs.mkdirSync(args.profile, { recursive: true });
  fs.mkdirSync(args.downloads, { recursive: true });
  try {
    ctx = await chromium.launchPersistentContext(args.profile, {
      channel: 'msedge', headless: args.headless, acceptDownloads: true, downloadsPath: args.downloads, viewport: null,
      // --offscreen: some services (WhatsApp Web) refuse headless browsers, so the status check runs
      // headed but far off-screen and minimized, never as an intrusive window.
      ...(args.offscreen ? { args: ['--window-position=-32000,-32000', '--window-size=800,600', '--start-minimized'] } : {}),
    });
  } catch (e) {
    const msg = e instanceof Error ? e.message : String(e);
    log('No se pudo iniciar Edge:', msg);
    // Edge exits with code 21 (content::RESULT_CODE_PROFILE_IN_USE) when another instance owns the
    // profile; Playwright logs it as `<process did exit: exitCode=21, …>`. Tell the Rust core so it
    // can free the profile and retry (PROTOCOL.md, `launch_failed`).
    if (isProfileLocked(msg)) send({ event: 'launch_failed', reason: 'profile_locked' });
    process.exit(1);
  }
  ctx.on('page', (p) => { active = p; });
  ctx.on('close', () => {
    if (closing) return;
    browserDead = true;
    for (const id of pending) send({ id, ok: false, error: { code: 'browser_closed', message: 'El navegador se cerró.' } });
    pending.clear();
    log('Edge se cerró inesperadamente.');
    process.exit(1);
  });
  active = ctx.pages()[0] ?? (await ctx.newPage());
  send({ event: 'ready', version: VERSION });

  let chain: Promise<void> = Promise.resolve();
  const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
  rl.on('line', (line) => {
    if (!line.trim()) return;
    try { const j = JSON.parse(line); if (typeof j?.id === 'number' || typeof j?.id === 'string') pending.add(j.id); } catch { /* handled in handle() */ }
    chain = chain.then(() => handle(line)).then(() => { if (closing) process.exit(0); });
  });
  rl.on('close', () => {
    chain = chain.then(async () => { closing = true; await ctx.close().catch(() => {}); process.exit(0); });
  });
}

main().catch((e) => { log('fatal:', e instanceof Error ? e.stack : String(e)); process.exit(1); });
