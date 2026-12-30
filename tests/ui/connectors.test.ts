import { describe, expect, it } from 'vitest';
import {
  emptyForm,
  formFromView,
  formToInput,
  hintBadges,
  levelLabel,
  parseLines,
  suggestedLevel,
  validateForm,
} from '../../src/lib/connectors';
import type { ConnectorToolView, ConnectorView } from '../../src/shared/types';

const tool = (over: Partial<ConnectorToolView> = {}): ConnectorToolView => ({
  name: 'echo',
  agentName: 'mcp_demo_echo',
  description: '',
  level: 'dangerous',
  readOnlyHint: null,
  destructiveHint: null,
  openWorldHint: null,
  ...over,
});

describe('suggestedLevel', () => {
  it('only suggests; never reads the level the user chose', () => {
    expect(suggestedLevel(tool({ readOnlyHint: true }))).toBe('read');
    expect(suggestedLevel(tool({ destructiveHint: true }))).toBe('dangerous');
    expect(suggestedLevel(tool({ readOnlyHint: false, destructiveHint: false }))).toBe('modify');
    expect(suggestedLevel(tool())).toBeNull();
    // A server claiming readOnly and destructive at once is not trusted: ask every time.
    expect(suggestedLevel(tool({ readOnlyHint: true, destructiveHint: true }))).toBe('dangerous');
  });
});

describe('hintBadges', () => {
  it('describes the server annotations in Spanish, flagged as the server\'s claim', () => {
    expect(hintBadges(tool())).toEqual([]);
    expect(hintBadges(tool({ readOnlyHint: true, openWorldHint: true }))).toEqual([
      'El servidor dice: solo lectura',
      'El servidor dice: accede a servicios externos',
    ]);
    expect(hintBadges(tool({ destructiveHint: true }))).toEqual(['El servidor dice: puede destruir datos']);
  });
});

describe('levelLabel', () => {
  it('labels every level', () => {
    expect(levelLabel('read')).toBe('Leer (automático)');
    expect(levelLabel('modify')).toBe('Modificar (según tu configuración)');
    expect(levelLabel('dangerous')).toBe('Preguntar siempre');
    expect(levelLabel('blocked')).toBe('Bloqueada');
  });
});

describe('parseLines', () => {
  it('splits one argument per line, trims, drops blanks', () => {
    expect(parseLines(' -y \n\n@scope/pkg\r\n  ')).toEqual(['-y', '@scope/pkg']);
    expect(parseLines('')).toEqual([]);
  });
});

describe('validateForm', () => {
  const ok = { ...emptyForm('stdio'), name: 'Demo', command: 'C:\\Program Files\\nodejs\\node.exe' };
  it('accepts a stdio connector with an absolute path or a trusted bare name', () => {
    expect(validateForm(ok)).toBeNull();
    expect(validateForm({ ...ok, command: 'npx' })).toBeNull();
  });
  it('requires a name', () => expect(validateForm({ ...ok, name: '  ' })).toMatch(/nombre/i));
  it('rejects shell strings and relative paths', () => {
    for (const bad of ['', 'server.exe', 'node && calc', 'node -e "1"', '..\\x.exe', 'powershell']) {
      expect(validateForm({ ...ok, command: bad }), bad).not.toBeNull();
    }
  });
  it('requires https for http connectors', () => {
    const h = { ...emptyForm('http'), name: 'Svc', url: 'https://mcp.example.com/mcp' };
    expect(validateForm(h)).toBeNull();
    for (const bad of ['', 'http://mcp.example.com', 'ftp://a.com', 'mcp.example.com', 'https://u:p@a.com/']) {
      expect(validateForm({ ...h, url: bad }), bad).not.toBeNull();
    }
  });
  it('checks environment variable names and rejects values for secrets', () => {
    const withEnv = (name: string, value = '', secret = false) => ({ ...ok, env: [{ name, value, secret }] });
    expect(validateForm(withEnv('GITHUB_TOKEN', '', true))).toBeNull();
    expect(validateForm(withEnv('1BAD'))).not.toBeNull();
    expect(validateForm(withEnv('PATH', 'x'))).not.toBeNull();
    expect(
      validateForm({
        ...ok,
        env: [
          { name: 'A', value: '', secret: false },
          { name: 'a', value: '', secret: false },
        ],
      }),
    ).not.toBeNull();
  });
});

describe('formToInput', () => {
  it('builds a stdio input without secret values', () => {
    const f = {
      ...emptyForm('stdio'),
      name: ' Demo ',
      command: ' npx ',
      argsText: '-y\n@scope/pkg\n',
      env: [
        { name: 'MODE', value: 'x', secret: false },
        { name: 'TOKEN', value: 'should-not-be-sent', secret: true },
      ],
    };
    const input = formToInput(f);
    expect(input).toEqual({
      name: 'Demo',
      kind: 'stdio',
      command: 'npx',
      args: ['-y', '@scope/pkg'],
      env: [
        { name: 'MODE', value: 'x', secret: false },
        { name: 'TOKEN', value: '', secret: true },
      ],
      enabled: true,
    });
    expect(JSON.stringify(input)).not.toContain('should-not-be-sent');
  });
  it('builds an http input with only the url', () => {
    expect(formToInput({ ...emptyForm('http'), name: 'Svc', url: ' https://a.example/mcp ' })).toEqual({
      name: 'Svc',
      kind: 'http',
      url: 'https://a.example/mcp',
      args: [],
      env: [],
      enabled: true,
    });
  });
  it('keeps the id when editing', () => {
    expect(formToInput({ ...emptyForm('http'), id: 'abc', name: 'S', url: 'https://a.example' }).id).toBe('abc');
  });
});

describe('formFromView', () => {
  it('round-trips a stored connector and never invents secret values', () => {
    const view: ConnectorView = {
      id: 'i',
      name: 'Demo',
      slug: 'demo',
      kind: 'stdio',
      command: 'npx',
      args: ['-y', 'pkg'],
      env: [{ name: 'TOKEN', value: '', secret: true, configured: true }],
      url: null,
      enabled: false,
      apiKeyConfigured: false,
      connected: false,
      lastError: null,
      tools: [],
    };
    const form = formFromView(view);
    expect(form).toMatchObject({ id: 'i', kind: 'stdio', command: 'npx', argsText: '-y\npkg', enabled: false });
    expect(form.env).toEqual([{ name: 'TOKEN', value: '', secret: true }]);
  });
});
