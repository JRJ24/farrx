import { test } from 'node:test';
import assert from 'node:assert/strict';
import { Sidecar } from './helpers.ts';

// A profile held by another Edge (S19, S29): the launch fails. The sidecar must say so with a
// `launch_failed` event (reason `profile_locked`) before exiting, so the Rust core can free the
// profile and retry, or show a clear message. Other launch failures must not claim a lock.

test('L1 second sidecar on a profile that is in use reports launch_failed/profile_locked', async () => {
  const holder = new Sidecar();
  await holder.ready();
  const second = new Sidecar(holder.profile);
  try {
    const code = await second.exit;
    assert.equal(code, 1, second.stderr);
    const ev = second.lines.find((m) => m.event === 'launch_failed');
    assert.ok(ev, `no launch_failed event; stdout=${second.raw.join('|')} stderr=${second.stderr}`);
    assert.equal(ev.reason, 'profile_locked', second.stderr);
    assert.equal(second.lines.some((m) => m.event === 'ready'), false);
  } finally {
    await second.stop();
    await holder.stop();
  }
});
