import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const script = fileURLToPath(new URL("../whisper.mjs", import.meta.url));

function run(args, input) {
  const r = spawnSync(process.execPath, [script, ...args], { input, encoding: "utf8" });
  return { code: r.status, out: r.stdout.trim() };
}

test("sin directorio de modelos devuelve error JSON", () => {
  const r = run([], Buffer.alloc(8));
  assert.equal(r.code, 1);
  assert.ok(JSON.parse(r.out).error);
});

test("audio vacío o truncado devuelve error JSON", () => {
  const dir = mkdtempSync(join(tmpdir(), "farrx-voice-"));
  for (const buf of [Buffer.alloc(0), Buffer.alloc(3)]) {
    const r = run([dir], buf);
    assert.equal(r.code, 1);
    assert.equal(JSON.parse(r.out).error, "audio inválido");
  }
});

test("sin modelo instalado falla sin acceder a la red", () => {
  const dir = mkdtempSync(join(tmpdir(), "farrx-voice-"));
  const r = run([dir], Buffer.alloc(64000));
  assert.equal(r.code, 1);
  assert.ok(JSON.parse(r.out).error);
});
