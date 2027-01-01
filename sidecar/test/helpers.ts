import { spawn, type ChildProcessWithoutNullStreams } from 'node:child_process';
import http from 'node:http';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
export const FILE_BYTES = 1234;

export async function startServer(): Promise<{ base: string; close: () => Promise<void> }> {
  const server = http.createServer((req, res) => {
    const p = new URL(req.url ?? '/', 'http://x').pathname;
    if (p === '/files/report.bin') {
      res.writeHead(200, { 'content-type': 'application/octet-stream', 'content-disposition': 'attachment; filename="report.bin"' });
      res.end(Buffer.alloc(FILE_BYTES, 7));
      return;
    }
    const alias: Record<string, string> = { '/-/login': 'probe-plain.html', '/app/sign-in': 'probe-plain.html', '/docs/author': 'probe-plain.html' };
    if (p === '/redirect') { // test-only: /redirect?to=/x.html
      const to = new URL(req.url ?? '/', 'http://x').searchParams.get('to') ?? '/';
      res.writeHead(302, { location: to }).end();
      return;
    }
    const aliased = alias[p];
    if (aliased) {
      res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
      res.end(fs.readFileSync(path.join(here, 'fixtures', aliased)));
      return;
    }
    const f = path.join(here, 'fixtures', path.basename(p));
    if (p.endsWith('.html') && fs.existsSync(f)) {
      res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
      res.end(fs.readFileSync(f));
      return;
    }
    res.writeHead(404).end('nope');
  });
  await new Promise<void>((r) => server.listen(0, '127.0.0.1', r));
  const port = (server.address() as { port: number }).port;
  return { base: `http://127.0.0.1:${port}`, close: () => new Promise((r) => { server.close(() => r()); server.closeAllConnections(); }) };
}

export type Msg = Record<string, any>;

export class Sidecar {
  proc: ChildProcessWithoutNullStreams;
  lines: Msg[] = [];
  raw: string[] = [];
  exit: Promise<number | null>;
  profile: string;
  private ownsProfile: boolean;
  downloads = fs.mkdtempSync(path.join(os.tmpdir(), 'farrx-dl-'));
  private waiters: Array<() => void> = [];
  private nextId = 1;
  stderr = '';

  constructor(profile?: string) {
    this.ownsProfile = !profile;
    this.profile = profile ?? fs.mkdtempSync(path.join(os.tmpdir(), 'farrx-prof-'));
    this.proc = spawn(process.execPath, [path.join(here, '..', 'dist', 'index.js'), '--profile', this.profile, '--downloads', this.downloads, '--headless'], { stdio: 'pipe' });
    let buf = '';
    this.proc.stdout.on('data', (d: Buffer) => {
      buf += d.toString('utf8');
      let i: number;
      while ((i = buf.indexOf('\n')) >= 0) {
        const line = buf.slice(0, i);
        buf = buf.slice(i + 1);
        this.raw.push(line);
        try { this.lines.push(JSON.parse(line)); } catch { this.lines.push({ _nonJson: line }); }
        this.waiters.splice(0).forEach((w) => w());
      }
    });
    this.proc.stderr.on('data', (d: Buffer) => { this.stderr += d.toString(); });
    this.exit = new Promise((r) => this.proc.on('exit', (c) => { this.waiters.splice(0).forEach((w) => w()); r(c); }));
  }

  async waitFor(pred: (m: Msg) => boolean, ms = 60000): Promise<Msg> {
    const end = Date.now() + ms;
    for (;;) {
      const m = this.lines.find(pred);
      if (m) return m;
      if (Date.now() > end) throw new Error('timeout waiting for sidecar output; stderr: ' + this.stderr);
      await new Promise<void>((r) => { this.waiters.push(r); setTimeout(r, 200); });
    }
  }

  ready() { return this.waitFor((m) => m.event === 'ready'); }

  async call(method: string, params: Msg = {}): Promise<Msg> {
    const id = this.nextId++;
    this.proc.stdin.write(JSON.stringify({ id, method, params }) + '\n');
    return this.waitFor((m) => m.id === id);
  }

  async stop() {
    if (this.proc.exitCode === null) { this.proc.stdin.end(); await Promise.race([this.exit, new Promise((r) => setTimeout(r, 15000))]); this.proc.kill(); }
    if (this.ownsProfile) fs.rmSync(this.profile, { recursive: true, force: true, maxRetries: 5 });
    fs.rmSync(this.downloads, { recursive: true, force: true, maxRetries: 5 });
  }
}
