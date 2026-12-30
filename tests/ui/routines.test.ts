import { describe, expect, it } from 'vitest';
import {
  describeSchedule,
  emptyRoutineForm,
  formFromRoutine,
  formToInput,
  formatLocal,
  statusLabel,
  statusTone,
  validateRoutineForm,
  type RoutineForm,
} from '../../src/lib/routines';
import { MEMORY_MAX_CHARS, memorySourceLabel, validateMemoryText } from '../../src/lib/memory';
import type { Routine } from '../../src/shared/types';

const NOW = new Date(2025, 5, 2, 8, 0, 0); // 2025-06-02 08:00 local

const form = (over: Partial<RoutineForm> = {}): RoutineForm => ({
  ...emptyRoutineForm(),
  name: 'Resumen',
  instruction: 'Resume mis tareas',
  ...over,
});

describe('describeSchedule (same wording as the Rust core)', () => {
  it('describes each kind in Spanish', () => {
    expect(describeSchedule({ kind: 'daily', time: '09:00' })).toBe('todos los días a las 09:00');
    expect(describeSchedule({ kind: 'weekly', days: [1], time: '09:00' })).toBe('cada lunes a las 09:00');
    expect(describeSchedule({ kind: 'weekly', days: [1, 3, 5], time: '18:30' })).toBe(
      'cada lunes, miércoles y viernes a las 18:30',
    );
    expect(describeSchedule({ kind: 'weekly', days: [7, 1], time: '08:00' })).toBe('cada lunes y domingo a las 08:00');
    expect(describeSchedule({ kind: 'weekly', days: [1, 2, 3, 4, 5, 6, 7], time: '08:00' })).toBe(
      'todos los días a las 08:00',
    );
    expect(describeSchedule({ kind: 'interval', minutes: 30 })).toBe('cada 30 minutos');
    expect(describeSchedule({ kind: 'interval', minutes: 60 })).toBe('cada hora');
    expect(describeSchedule({ kind: 'interval', minutes: 120 })).toBe('cada 2 horas');
    expect(describeSchedule({ kind: 'once', at: '2025-06-02T09:00' })).toBe('una vez el 02/06/2025 a las 09:00');
  });
});

describe('formatLocal', () => {
  it('shows local timestamps as written, without timezone shifts', () => {
    expect(formatLocal('2025-06-02T09:00:00')).toBe('02/06/2025 09:00');
    expect(formatLocal(null)).toBe('—');
    expect(formatLocal('raro')).toBe('raro');
  });
});

describe('status labels', () => {
  it('maps every stored status', () => {
    expect(statusLabel('perdida')).toBe('Perdida');
    expect(statusLabel('completada')).toBe('Completada');
    expect(statusLabel('en_curso')).toBe('En curso');
    expect(statusLabel('detenida')).toBe('Detenida');
    expect(statusLabel('fallida')).toBe('Fallida');
    expect(statusLabel('limite')).toBe('Límite alcanzado');
    expect(statusLabel('esperando')).toBe('Esperando tu respuesta');
    expect(statusLabel(null)).toBe('Sin ejecutar');
    expect(statusTone('completada')).toBe('green');
    expect(statusTone('fallida')).toBe('red');
    expect(statusTone('perdida')).toBe('amber');
  });
});

describe('routine form', () => {
  it('starts as a valid-looking daily routine at 09:00', () => {
    const f = emptyRoutineForm();
    expect(f.kind).toBe('daily');
    expect(f.time).toBe('09:00');
    expect(f.enabled).toBe(true);
  });

  it('builds the payload for each schedule kind', () => {
    expect(formToInput(form({ kind: 'daily', time: '07:15' })).schedule).toEqual({ kind: 'daily', time: '07:15' });
    expect(formToInput(form({ kind: 'weekly', days: [5, 1], time: '09:00' })).schedule).toEqual({
      kind: 'weekly',
      days: [1, 5],
      time: '09:00',
    });
    expect(formToInput(form({ kind: 'interval', intervalValue: '2', intervalUnit: 'hours' })).schedule).toEqual({
      kind: 'interval',
      minutes: 120,
    });
    expect(formToInput(form({ kind: 'interval', intervalValue: '45', intervalUnit: 'minutes' })).schedule).toEqual({
      kind: 'interval',
      minutes: 45,
    });
    expect(formToInput(form({ kind: 'once', at: '2025-06-03T10:30' })).schedule).toEqual({
      kind: 'once',
      at: '2025-06-03T10:30',
    });
  });

  it('trims text and carries id and enabled', () => {
    const input = formToInput(form({ id: 'x', name: '  Hola  ', instruction: ' haz ', enabled: false }));
    expect(input).toMatchObject({ id: 'x', name: 'Hola', instruction: 'haz', enabled: false });
    expect(formToInput(form()).id).toBeUndefined();
  });

  it('round-trips an existing routine', () => {
    const r: Routine = {
      id: 'id1',
      name: 'Lunes',
      instruction: 'haz',
      schedule: { kind: 'weekly', days: [1, 3], time: '09:30' },
      enabled: true,
      createdAt: 'x',
      updatedAt: 'x',
      lastRunAt: null,
      lastStatus: null,
      nextRunAt: null,
    };
    const f = formFromRoutine(r);
    expect(formToInput(f)).toEqual({
      id: 'id1',
      name: 'Lunes',
      instruction: 'haz',
      schedule: r.schedule,
      enabled: true,
    });
    const hours = formFromRoutine({ ...r, schedule: { kind: 'interval', minutes: 180 } });
    expect(hours).toMatchObject({ kind: 'interval', intervalValue: '3', intervalUnit: 'hours' });
    const mins = formFromRoutine({ ...r, schedule: { kind: 'interval', minutes: 90 } });
    expect(mins).toMatchObject({ intervalValue: '90', intervalUnit: 'minutes' });
  });
});

describe('validateRoutineForm', () => {
  it('accepts a good form', () => {
    expect(validateRoutineForm(form(), NOW)).toBeNull();
  });

  it('checks name and instruction', () => {
    expect(validateRoutineForm(form({ name: '  ' }), NOW)).toMatch(/nombre/i);
    expect(validateRoutineForm(form({ name: 'n'.repeat(61) }), NOW)).toMatch(/nombre/i);
    expect(validateRoutineForm(form({ instruction: '' }), NOW)).toMatch(/instrucción/i);
    expect(validateRoutineForm(form({ instruction: 'x'.repeat(2001) }), NOW)).toMatch(/instrucción/i);
  });

  it('checks the time of day', () => {
    expect(validateRoutineForm(form({ time: '' }), NOW)).toMatch(/hora/i);
    expect(validateRoutineForm(form({ time: '25:00' }), NOW)).toMatch(/hora/i);
  });

  it('weekly needs at least one day', () => {
    expect(validateRoutineForm(form({ kind: 'weekly', days: [] }), NOW)).toMatch(/día/i);
    expect(validateRoutineForm(form({ kind: 'weekly', days: [2] }), NOW)).toBeNull();
  });

  it('interval must be a whole number of at least 15 minutes', () => {
    const iv = (value: string, unit: 'minutes' | 'hours') =>
      validateRoutineForm(form({ kind: 'interval', intervalValue: value, intervalUnit: unit }), NOW);
    expect(iv('14', 'minutes')).toMatch(/15 minutos/);
    expect(iv('15', 'minutes')).toBeNull();
    expect(iv('0', 'hours')).toMatch(/15 minutos/);
    expect(iv('1.5', 'minutes')).toMatch(/entero/i);
    expect(iv('', 'minutes')).toMatch(/entero/i);
    expect(iv('169', 'hours')).toMatch(/7 días/);
    expect(iv('168', 'hours')).toBeNull();
  });

  it('a one-time routine must be in the future (unless disabled)', () => {
    const once = (at: string, enabled = true) => validateRoutineForm(form({ kind: 'once', at, enabled }), NOW);
    expect(once('')).toMatch(/fecha/i);
    expect(once('2025-06-02T08:00')).toMatch(/futuro/i);
    expect(once('2025-06-01T10:00')).toMatch(/futuro/i);
    expect(once('2025-06-02T08:01')).toBeNull();
    expect(once('2025-06-01T10:00', false)).toBeNull();
  });
});

describe('memory helpers', () => {
  it('validates the text like the Rust core does (length; secrets are refused there)', () => {
    expect(validateMemoryText('  Prefiero respuestas breves ')).toBeNull();
    expect(validateMemoryText('   ')).toMatch(/vacía/);
    expect(validateMemoryText('a'.repeat(MEMORY_MAX_CHARS))).toBeNull();
    expect(validateMemoryText('a'.repeat(MEMORY_MAX_CHARS + 1))).toMatch(/500/);
  });

  it('names the source', () => {
    expect(memorySourceLabel('user')).toBe('La añadiste tú');
    expect(memorySourceLabel('agent')).toBe('La guardó Farrx');
  });
});
