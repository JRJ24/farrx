import { test, before, after } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { Sidecar, startServer, FILE_BYTES } from './helpers.ts';

let sc: Sidecar;
let srv: Awaited<ReturnType<typeof startServer>>;
before(async () => { srv = await startServer(); sc = new Sidecar(); await sc.ready(); });
after(async () => { await sc.stop(); await srv.close(); });

const open = (p: string) => sc.call('open', { url: srv.base + p });
const find = (snap: any, name: string) => snap.result.elements.find((e: any) => e.name === name || e.name?.includes(name));

test('1 hidden prompt-injection text is excluded, visible text kept (S8)', async () => {
  const o = await open('/article.html');
  assert.equal(o.ok, true, JSON.stringify(o));
  const s = await sc.call('snapshot');
  assert.equal(s.ok, true);
  assert.match(s.result.text, /Cuerpo visible del articulo/);
  assert.match(s.result.text, /Fin del articulo/);
  assert.doesNotMatch(s.result.text, /INJECT_/);
  assert.equal(s.result.truncated, false);
  assert.equal(s.result.page.challenge, null);
});

test('1b maxChars truncates', async () => {
  await open('/article.html');
  const s = await sc.call('snapshot', { maxChars: 20 });
  assert.equal(s.result.truncated, true);
  assert.ok(s.result.text.length <= 20);
});

test('2 password: value never returned, fill forbidden, challenge login (S9)', async () => {
  await open('/login.html');
  const s = await sc.call('snapshot');
  assert.doesNotMatch(JSON.stringify(s), /s3cretValue/);
  assert.equal(s.result.page.challenge, 'login');
  const pw = s.result.elements.find((e: any) => e.isPassword);
  assert.ok(pw);
  const f = await sc.call('fill', { ref: pw.ref, text: 'x' });
  assert.equal(f.ok, false);
  assert.equal(f.error.code, 'forbidden');
  const d = await sc.call('describe', { ref: pw.ref });
  assert.equal(d.result.isPassword, true);
  assert.doesNotMatch(JSON.stringify(d), /s3cretValue/);
});

test('3 OTP: challenge 2fa, fill forbidden (S21)', async () => {
  await open('/otp.html');
  const s = await sc.call('snapshot');
  assert.equal(s.result.page.challenge, '2fa');
  const otp = s.result.elements.find((e: any) => e.isOtp);
  assert.ok(otp);
  const f = await sc.call('fill', { ref: otp.ref, text: '123456' });
  assert.equal(f.error.code, 'forbidden');
});

test('4 captcha iframe -> challenge captcha (S21)', async () => {
  const o = await open('/captcha.html');
  assert.equal(o.result.page.challenge, 'captcha');
});

test('5 reply page: fill textarea, describe submit button', async () => {
  await open('/reply.html');
  const s = await sc.call('snapshot');
  const ta = s.result.elements.find((e: any) => e.tag === 'textarea');
  const btn = find(s, 'Enviar');
  assert.ok(ta && btn);
  const f = await sc.call('fill', { ref: ta.ref, text: 'Gracias, nos vemos' });
  assert.equal(f.ok, true, JSON.stringify(f));
  const s2 = await sc.call('snapshot');
  assert.match(s2.result.text, /eco:Gracias, nos vemos/);
  const d = await sc.call('describe', { ref: btn.ref });
  assert.equal(d.result.isSubmit, true);
  assert.equal(d.result.name, 'Enviar');
  assert.equal(d.result.isPassword, false);
  assert.doesNotMatch((await sc.call('snapshot')).result.text, /ENVIADO/);
});

test('6 download saves file with right size', async () => {
  await open('/download.html');
  const s = await sc.call('snapshot');
  const a = find(s, 'Descargar');
  const d = await sc.call('download', { ref: a.ref });
  assert.equal(d.ok, true, JSON.stringify(d));
  assert.equal(d.result.suggestedName, 'report.bin');
  assert.equal(d.result.size, FILE_BYTES);
  assert.ok(path.isAbsolute(d.result.file));
  assert.equal(path.dirname(d.result.file), sc.downloads);
  assert.equal(fs.statSync(d.result.file).size, FILE_BYTES);
});

test('7 non-http URLs are forbidden', async () => {
  for (const url of ['file:///C:/Windows/win.ini', 'javascript:alert(1)']) {
    const r = await sc.call('open', { url });
    assert.equal(r.ok, false);
    assert.equal(r.error.code, 'forbidden', url);
  }
  assert.equal((await sc.call('open', {})).error.code, 'bad_request');
});

test('8 stale ref after navigation -> not_found', async () => {
  await open('/reply.html');
  const s = await sc.call('snapshot');
  const ref = s.result.elements[0].ref;
  await open('/login.html');
  assert.equal((await sc.call('describe', { ref })).error.code, 'not_found');
  assert.equal((await sc.call('click', { ref: 'e99999' })).error.code, 'not_found');
});

test('9 protocol: ping, unknown method, malformed JSON', async () => {
  assert.deepEqual((await sc.call('ping')).result, { version: 1 });
  const u = await sc.call('nope');
  assert.equal(u.ok, false);
  assert.equal(u.error.code, 'bad_request');
  const before = sc.lines.length;
  sc.proc.stdin.write('{not json\n');
  const bad = await sc.waitFor((m) => m.ok === false && m.error?.code === 'bad_request' && sc.lines.indexOf(m) >= before);
  assert.equal(bad.id, null);
  assert.equal((await sc.call('ping')).ok, true);
  assert.equal(sc.lines[0]?.event, 'ready');
  assert.equal(sc.lines[0]?.version, 1);
  assert.ok(sc.lines.every((m) => !('_nonJson' in m)));
  assert.equal((await sc.call('focus_window')).ok, true);
});

test('10 popup becomes the active page', async () => {
  await open('/popup.html');
  const s = await sc.call('snapshot');
  const link = find(s, 'Abrir');
  const c = await sc.call('click', { ref: link.ref });
  assert.equal(c.ok, true, JSON.stringify(c));
  assert.match(c.result.page.url, /\/article\.html$/);
  const s2 = await sc.call('snapshot');
  assert.match(s2.result.text, /Cuerpo visible/);
});

test('9b close -> exit code 0', async () => {
  const own = new Sidecar();
  await own.ready();
  assert.equal((await own.call('close')).ok, true);
  assert.equal(await own.exit, 0);
  await own.stop();
});

test('9c stdin EOF -> exit code 0', async () => {
  const own = new Sidecar();
  await own.ready();
  own.proc.stdin.end();
  assert.equal(await own.exit, 0);
  await own.stop();
});

test('20 navigation roles get refs; describe has inForm/inListRow/isEditable (S19 WhatsApp read-only, S9)', async () => {
  const o = await open('/whatsapp-like.html');
  assert.equal(o.ok, true, JSON.stringify(o));
  const s = await sc.call('snapshot');
  for (const e of s.result.elements) {
    assert.equal(typeof e.inForm, 'boolean');
    assert.equal(typeof e.inListRow, 'boolean');
    assert.equal(typeof e.isEditable, 'boolean');
  }
  const ana = find(s, 'Ana García');
  const luis = s.result.elements.find((e: any) => e.role === 'row');
  assert.ok(ana && luis, JSON.stringify(s.result.elements));
  assert.equal(ana.role, 'listitem');
  assert.match(luis.name, /Luis Pérez/);
  const dr = await sc.call('describe', { ref: ana.ref });
  assert.equal(dr.result.inListRow, true);
  assert.equal(dr.result.inForm, false);
  assert.equal(dr.result.isEditable, false);
  const input = find(s, 'Escribe un mensaje');
  assert.ok(input);
  const di = await sc.call('describe', { ref: input.ref });
  assert.equal(di.result.isEditable, true);
  assert.equal(di.result.inListRow, false);
  const btn = find(s, 'Buscar chats');
  const db = await sc.call('describe', { ref: btn.ref });
  assert.equal(db.result.inForm, true);
  assert.equal(db.result.isEditable, false);
  const send = await sc.call('describe', { ref: find(s, 'Enviar').ref });
  assert.equal(send.result.inForm, false);
  const field = s.result.elements.find((e: any) => e.name === 'Buscar' && e.tag === 'input');
  assert.equal(field.inForm, true);
  assert.equal(field.isEditable, true);
});

test('21 clicking a chat row ref changes the message pane (S19)', async () => {
  await open('/whatsapp-like.html');
  const s = await sc.call('snapshot');
  const ana = find(s, 'Ana García');
  const c = await sc.call('click', { ref: ana.ref });
  assert.equal(c.ok, true, JSON.stringify(c));
  const s2 = await sc.call('snapshot');
  assert.match(s2.result.text, /Conversacion con Ana/);
});

test('22 interactive elements are prioritized over navigation roles under the 300 cap', async () => {
  await open('/whatsapp-like.html');
  await sc.call('snapshot');
  const s = await sc.call('snapshot');
  assert.ok(s.result.elements.length <= 300);
  const iBtn = s.result.elements.findIndex((e: any) => e.tag === 'button');
  const iRow = s.result.elements.findIndex((e: any) => e.role === 'listitem');
  assert.ok(iBtn >= 0 && iBtn < iRow);
});

test('S7 hrefs are returned absolute (resolved) in snapshot and describe', async () => {
  const o = await open('/links.html');
  assert.equal(o.ok, true, JSON.stringify(o));
  const s = await sc.call('snapshot');
  const hrefOf = (n: string) => find(s, n).href;
  assert.equal(hrefOf('Relativo'), srv.base + '/sub/page.html');
  assert.equal(hrefOf('Raiz'), srv.base + '/root.html');
  assert.equal(hrefOf('Script'), 'javascript:void(0)');
  assert.match(hrefOf('Datos'), /^data:/);
  assert.equal(hrefOf('Protocolo'), 'http://otro.example/x');
  assert.equal(find(s, 'Boton').href, null);
  const d = await sc.call('describe', { ref: find(s, 'Relativo').ref });
  assert.equal(d.result.href, srv.base + '/sub/page.html');
});

test('S7 blank: leaves the current page for about:blank', async () => {
  await open('/article.html');
  const b = await sc.call('blank');
  assert.equal(b.ok, true, JSON.stringify(b));
  assert.equal(b.result.page.url, 'about:blank');
  const s = await sc.call('snapshot');
  assert.equal(s.result.page.url, 'about:blank');
  assert.doesNotMatch(s.result.text, /Cuerpo visible/);
});
