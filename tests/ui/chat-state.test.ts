import { describe, expect, it } from 'vitest';
import {
  chatReducer,
  initialChatState,
  isRunning,
  isScreenshotConfirmation,
  isScreenshotEgress,
  screenshotCount,
  statusLabel,
  type ChatState,
} from '../../src/lib/chat-state';
import type { AgentEvent, ConfirmationRequest } from '../../src/shared/types';

const run = (events: AgentEvent[], from: ChatState = initialChatState) => events.reduce(chatReducer, from);
const started: AgentEvent = { type: 'task-started', taskId: 't1', conversationId: 'c1' };
const req = (id: string, taskId = 't1'): ConfirmationRequest => ({
  id, taskId, tool: 'fs_delete', action: 'Borrar', target: 'C:\\x', level: 'dangerous', reason: 'r', details: '{"a":1}',
});

describe('chatReducer', () => {
  it('task-started begins a running task and resets task data', () => {
    const s = run([started, { type: 'text-delta', taskId: 't1', delta: 'x' }, { type: 'task-started', taskId: 't2', conversationId: 'c2' }]);
    expect(s).toMatchObject({ taskId: 't2', conversationId: 'c2', status: 'running', streamingText: '' });
    expect(isRunning(s)).toBe(true);
  });
  it('repeated task-started for same task is idempotent', () => {
    const s = run([started, { type: 'text-delta', taskId: 't1', delta: 'x' }, started]);
    expect(s.streamingText).toBe('x');
  });
  it('accumulates text deltas', () => {
    const s = run([started, { type: 'text-delta', taskId: 't1', delta: 'Ho' }, { type: 'text-delta', taskId: 't1', delta: 'la' }]);
    expect(s.streamingText).toBe('Hola');
  });
  it('replaces the plan', () => {
    const s = run([
      started,
      { type: 'plan', taskId: 't1', steps: [{ title: 'a', status: 'pending' }] },
      { type: 'plan', taskId: 't1', steps: [{ title: 'a', status: 'done' }, { title: 'b', status: 'in_progress' }] },
    ]);
    expect(s.plan.map((p) => p.status)).toEqual(['done', 'in_progress']);
  });
  it('tracks tool activity and updates the running entry', () => {
    const base = { type: 'tool', taskId: 't1', tool: 'fs_read', action: 'Leer', target: 'a.txt' } as const;
    const s = run([started, { ...base, status: 'running' }, { ...base, target: 'b.txt', status: 'running' }, { ...base, status: 'ok', message: 'listo' }]);
    expect(s.tools).toHaveLength(2);
    expect(s.tools[0]).toMatchObject({ target: 'a.txt', status: 'ok', message: 'listo' });
    expect(s.tools[1]).toMatchObject({ target: 'b.txt', status: 'running' });
  });
  it('appends a tool result without prior running entry', () => {
    const s = run([started, { type: 'tool', taskId: 't1', tool: 'x', action: 'a', target: 't', status: 'denied' }]);
    expect(s.tools).toHaveLength(1);
    expect(s.tools[0]?.status).toBe('denied');
  });
  it('confirm queue is FIFO and confirm-resolved removes by id', () => {
    let s = run([started, { type: 'confirm-request', request: req('a') }, { type: 'confirm-request', request: req('b') }, { type: 'confirm-request', request: req('c') }]);
    expect(s.confirmQueue.map((r) => r.id)).toEqual(['a', 'b', 'c']);
    s = run([{ type: 'confirm-resolved', id: 'a', approved: true }], s);
    expect(s.confirmQueue[0]?.id).toBe('b');
    s = run([{ type: 'confirm-resolved', id: 'c', approved: false }, { type: 'confirm-resolved', id: 'zzz', approved: false }], s);
    expect(s.confirmQueue.map((r) => r.id)).toEqual(['b']);
  });
  it('does not duplicate a confirm request and keeps the queue across new tasks', () => {
    const s = run([started, { type: 'confirm-request', request: req('a') }, { type: 'confirm-request', request: req('a') }, { type: 'task-started', taskId: 't2', conversationId: 'c' }]);
    expect(s.confirmQueue).toHaveLength(1);
  });
  it('records egress notices', () => {
    const entry = { ts: 'x', taskId: 't1', provider: 'anthropic', model: 'm', textBytes: 2048, imageCount: 1, summary: 's' };
    const s = run([started, { type: 'egress', taskId: 't1', entry }]);
    expect(s.egress).toEqual([entry]);
  });
  it('tracks usage', () => {
    const s = run([started, { type: 'usage', taskId: 't1', steps: 3, costUsd: 0.12 }]);
    expect(s).toMatchObject({ steps: 3, costUsd: 0.12 });
  });
  it('task-finished sets status/message, stops running, drops that task confirmations', () => {
    const s = run([started, { type: 'confirm-request', request: req('a') }, { type: 'confirm-request', request: req('b', 'other') }, { type: 'task-finished', taskId: 't1', status: 'completed', message: 'ok' }]);
    expect(s).toMatchObject({ status: 'completed', finishMessage: 'ok' });
    expect(isRunning(s)).toBe(false);
    expect(s.confirmQueue.map((r) => r.id)).toEqual(['b']);
  });
  it('labels every status in Spanish', () => {
    expect(statusLabel('completed')).toBe('Completada');
    expect(statusLabel('waiting_user')).toBe('Esperando tu respuesta');
    expect(statusLabel('stopped')).toBe('Detenida');
    expect(statusLabel('failed')).toBe('Fallida');
    expect(statusLabel('limit_reached')).toBe('Límite alcanzado');
    expect(statusLabel('running')).toBe('En curso');
  });
  it('ignores events for unknown task ids and before task-started', () => {
    const early: AgentEvent[] = [{ type: 'text-delta', taskId: 't1', delta: 'x' }, { type: 'task-finished', taskId: 't1', status: 'failed', message: '' }];
    expect(run(early)).toBe(initialChatState);
    const s = run([started]);
    const evs: AgentEvent[] = [
      { type: 'text-delta', taskId: 'zz', delta: 'x' },
      { type: 'plan', taskId: 'zz', steps: [] },
      { type: 'usage', taskId: 'zz', steps: 9, costUsd: 9 },
      { type: 'task-finished', taskId: 'zz', status: 'failed', message: '' },
    ];
    expect(run(evs, s)).toBe(s);
  });
});

describe('screenshot egress (S11)', () => {
  const notice = (imageCount: number) => ({ ts: 'x', taskId: 't1', provider: 'anthropic', model: 'm', textBytes: 10, imageCount, summary: 's' });
  it('flags only egress notices that carry images', () => {
    expect(isScreenshotEgress(notice(1))).toBe(true);
    expect(isScreenshotEgress(notice(0))).toBe(false);
  });
  it('counts the screenshots sent during the task', () => {
    const s = run([started, { type: 'egress', taskId: 't1', entry: notice(0) }, { type: 'egress', taskId: 't1', entry: notice(1) }, { type: 'egress', taskId: 't1', entry: notice(2) }]);
    expect(screenshotCount(s)).toBe(3);
    expect(screenshotCount(initialChatState)).toBe(0);
  });
  it('recognizes the confirmation that sends a screenshot by its tool', () => {
    expect(isScreenshotConfirmation({ tool: 'screen_capture' })).toBe(true);
    expect(isScreenshotConfirmation({ tool: 'mouse_click' })).toBe(false);
    expect(isScreenshotConfirmation(req('a'))).toBe(false);
  });
});
