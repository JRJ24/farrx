import { test, before, after } from 'node:test';
import assert from 'node:assert/strict';
import { Sidecar, startServer } from './helpers.ts';
import { classify, type Signals } from '../src/probe.ts';

// session_probe (S19, S29). Only local 127.0.0.1 fixtures; hosts of real services are
// simulated with paths, redirects and page content, never by contacting them.

let sc: Sidecar;
let srv: Awaited<ReturnType<typeof startServer>>;
before(async () => { srv = await startServer(); sc = new Sidecar(); await sc.ready(); });
after(async () => { await sc.stop(); await srv.close(); });

const probe = (kind: string, p: string, extra: Record<string, unknown> = {}) => sc.call('session_probe', { url: srv.base + p, kind, waitMs: 400, ...extra });

const none: Signals = { challenge: null, emailForm: false, qr: false, chatList: false };

test('P1 google: redirect to a sign-in page (visible email form) -> loggedIn false', async () => {
  const r = await probe('google', '/redirect?to=/probe-google-signin.html');
  assert.equal(r.ok, true, JSON.stringify(r));
  assert.equal(r.result.loggedIn, false);
  assert.match(r.result.finalUrl, /probe-google-signin\.html$/);
  assert.equal(typeof r.result.reason, 'string');
});

test('P2 google: signed-in page -> loggedIn true', async () => {
  const r = await probe('google', '/probe-google-home.html');
  assert.equal(r.result.loggedIn, true);
});

test('P3 asana: visible login form -> false; plain app page -> true; /-/login path -> false', async () => {
  assert.equal((await probe('asana', '/probe-asana-login.html')).result.loggedIn, false);
  assert.equal((await probe('asana', '/probe-plain.html')).result.loggedIn, true);
  assert.equal((await probe('asana', '/-/login')).result.loggedIn, false);
});

test('P4 whatsapp: QR landing -> false; chat list -> true; neither -> null with a reason', async () => {
  assert.equal((await probe('whatsapp', '/probe-wa-qr.html')).result.loggedIn, false);
  assert.equal((await probe('whatsapp', '/probe-wa-chats.html')).result.loggedIn, true);
  const u = await probe('whatsapp', '/probe-wa-empty.html');
  assert.equal(u.result.loggedIn, null);
  assert.ok(u.result.reason.length > 0);
});

test('P5 custom: password field or login-like path -> false; else true; hidden password ignored', async () => {
  assert.equal((await probe('custom', '/probe-custom-login.html')).result.loggedIn, false);
  assert.equal((await probe('custom', '/app/sign-in')).result.loggedIn, false);
  assert.equal((await probe('custom', '/probe-plain.html')).result.loggedIn, true);
  assert.equal((await probe('custom', '/probe-hidden-password.html')).result.loggedIn, true);
  assert.equal((await probe('custom', '/docs/author')).result.loggedIn, true, '"author" is not "auth"');
});

test('P6 captcha / 2fa -> null (S21: never evaded, the user must act)', async () => {
  const c = await probe('google', '/captcha.html');
  assert.equal(c.result.loggedIn, null);
  assert.match(c.result.reason, /captcha|verificación/i);
  const o = await probe('custom', '/otp.html');
  assert.equal(o.result.loggedIn, null);
});

test('P7 result carries only finalUrl, loggedIn and reason; the URL has no query or fragment (S9)', async () => {
  const r = await probe('custom', '/probe-plain.html?token=SECRETO#frag');
  assert.deepEqual(Object.keys(r.result).sort(), ['finalUrl', 'loggedIn', 'reason']);
  assert.doesNotMatch(JSON.stringify(r), /SECRETO|frag|Contenido sin formulario/);
  const pw = await probe('custom', '/login.html');
  assert.doesNotMatch(JSON.stringify(pw), /s3cretValue|yo@example/);
});

test('P8 bad requests: non-http url, unknown kind, bad waitMs; unreachable host -> null', async () => {
  const a = await sc.call('session_probe', { url: 'file:///C:/Windows/win.ini', kind: 'custom' });
  assert.equal(a.ok, false);
  assert.equal(a.error.code, 'forbidden');
  const b = await sc.call('session_probe', { url: srv.base + '/x.html', kind: 'otro' });
  assert.equal(b.error.code, 'bad_request');
  const c = await sc.call('session_probe', { url: srv.base + '/x.html', kind: 'custom', waitMs: 999999 });
  assert.equal(c.error.code, 'bad_request');
  const d = await sc.call('session_probe', { url: 'http://127.0.0.1:1/', kind: 'custom', waitMs: 100 });
  assert.equal(d.ok, true);
  assert.equal(d.result.loggedIn, null);
});

test('P9 classify: host rules for Google and the generic login paths', () => {
  assert.equal(classify('google', 'https://accounts.google.com/v3/signin', none).loggedIn, false);
  assert.equal(classify('google', 'https://mail.google.com/mail/u/0/', none).loggedIn, true);
  assert.equal(classify('google', 'https://drive.google.com/', { ...none, emailForm: true }).loggedIn, false);
  assert.equal(classify('asana', 'https://app.asana.com/-/login', none).loggedIn, false);
  assert.equal(classify('asana', 'https://app.asana.com/0/home', none).loggedIn, true);
  assert.equal(classify('whatsapp', 'https://web.whatsapp.com/', { ...none, qr: true }).loggedIn, false);
  assert.equal(classify('whatsapp', 'https://web.whatsapp.com/', { ...none, chatList: true }).loggedIn, true);
  assert.equal(classify('whatsapp', 'https://web.whatsapp.com/', none).loggedIn, null);
  assert.equal(classify('custom', 'https://x.example.com/users/login', none).loggedIn, false);
  assert.equal(classify('custom', 'https://x.example.com/Auth/callback', none).loggedIn, false);
  assert.equal(classify('custom', 'https://x.example.com/author', none).loggedIn, true);
  assert.equal(classify('custom', 'https://x.example.com/', { ...none, challenge: 'login' }).loggedIn, false);
  assert.equal(classify('custom', 'https://x.example.com/', { ...none, challenge: 'captcha' }).loggedIn, null);
  assert.equal(classify('custom', 'https://x.example.com/', { ...none, challenge: '2fa' }).loggedIn, null);
});
