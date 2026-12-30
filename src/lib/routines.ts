import type { Routine, RoutineInput, Schedule } from '../shared/types';
import type { Tone } from '../components/ui';

export type ScheduleKind = Schedule['kind'];
export type IntervalUnit = 'minutes' | 'hours';

export const MIN_INTERVAL_MINUTES = 15;
export const MAX_INTERVAL_MINUTES = 7 * 24 * 60;
export const MAX_NAME_CHARS = 60;
export const MAX_INSTRUCTION_CHARS = 2000;

/** 1 = lunes … 7 = domingo. */
export const WEEK_DAYS: readonly { value: number; label: string; short: string }[] = [
  { value: 1, label: 'lunes', short: 'L' },
  { value: 2, label: 'martes', short: 'M' },
  { value: 3, label: 'miércoles', short: 'X' },
  { value: 4, label: 'jueves', short: 'J' },
  { value: 5, label: 'viernes', short: 'V' },
  { value: 6, label: 'sábado', short: 'S' },
  { value: 7, label: 'domingo', short: 'D' },
];

/** Form state of the create/edit routine screen. */
export interface RoutineForm {
  id?: string;
  name: string;
  instruction: string;
  enabled: boolean;
  kind: ScheduleKind;
  /** `YYYY-MM-DDTHH:MM` (datetime-local), for `once`. */
  at: string;
  /** `HH:MM`, for `daily` and `weekly`. */
  time: string;
  days: number[];
  intervalValue: string;
  intervalUnit: IntervalUnit;
}

export function emptyRoutineForm(): RoutineForm {
  return {
    name: '',
    instruction: '',
    enabled: true,
    kind: 'daily',
    at: '',
    time: '09:00',
    days: [1],
    intervalValue: '60',
    intervalUnit: 'minutes',
  };
}

export function formFromRoutine(r: Routine): RoutineForm {
  const base: RoutineForm = { ...emptyRoutineForm(), id: r.id, name: r.name, instruction: r.instruction, enabled: r.enabled, kind: r.schedule.kind };
  const s = r.schedule;
  switch (s.kind) {
    case 'once':
      return { ...base, at: s.at };
    case 'daily':
      return { ...base, time: s.time };
    case 'weekly':
      return { ...base, time: s.time, days: [...s.days] };
    case 'interval':
      return s.minutes % 60 === 0
        ? { ...base, intervalValue: String(s.minutes / 60), intervalUnit: 'hours' }
        : { ...base, intervalValue: String(s.minutes), intervalUnit: 'minutes' };
  }
}

function intervalMinutes(f: RoutineForm): number {
  const n = Number(f.intervalValue);
  return f.intervalUnit === 'hours' ? n * 60 : n;
}

export function scheduleFromForm(f: RoutineForm): Schedule {
  switch (f.kind) {
    case 'once':
      return { kind: 'once', at: f.at };
    case 'daily':
      return { kind: 'daily', time: f.time };
    case 'weekly':
      return { kind: 'weekly', days: [...new Set(f.days)].sort((a, b) => a - b), time: f.time };
    case 'interval':
      return { kind: 'interval', minutes: intervalMinutes(f) };
  }
}

/** Payload for `routines_save`. */
export function formToInput(f: RoutineForm): RoutineInput {
  return {
    ...(f.id ? { id: f.id } : {}),
    name: f.name.trim(),
    instruction: f.instruction.trim(),
    schedule: scheduleFromForm(f),
    enabled: f.enabled,
  };
}

const TIME_RE = /^([01]\d|2[0-3]):[0-5]\d$/;
const AT_RE = /^\d{4}-\d{2}-\d{2}T([01]\d|2[0-3]):[0-5]\d$/;

const pad = (n: number) => String(n).padStart(2, '0');

/** `YYYY-MM-DDTHH:MM` of a Date in local time. */
export function localMinute(d: Date): string {
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

/** Early, friendly check; Rust validates everything again. Returns a Spanish message or null. */
export function validateRoutineForm(f: RoutineForm, now: Date = new Date()): string | null {
  const name = f.name.trim();
  if (name === '' || [...name].length > MAX_NAME_CHARS) return `El nombre debe tener entre 1 y ${MAX_NAME_CHARS} caracteres.`;
  const instruction = f.instruction.trim();
  if (instruction === '' || [...instruction].length > MAX_INSTRUCTION_CHARS) {
    return `La instrucción debe tener entre 1 y ${MAX_INSTRUCTION_CHARS} caracteres.`;
  }
  switch (f.kind) {
    case 'daily':
      return TIME_RE.test(f.time) ? null : 'Indica la hora (HH:MM).';
    case 'weekly':
      if (!TIME_RE.test(f.time)) return 'Indica la hora (HH:MM).';
      return f.days.length === 0 ? 'Elige al menos un día de la semana.' : null;
    case 'interval': {
      const n = Number(f.intervalValue);
      if (f.intervalValue.trim() === '' || !Number.isInteger(n)) return 'El intervalo debe ser un número entero.';
      const minutes = intervalMinutes(f);
      if (minutes < MIN_INTERVAL_MINUTES) return `El intervalo mínimo es de ${MIN_INTERVAL_MINUTES} minutos.`;
      if (minutes > MAX_INTERVAL_MINUTES) return 'El intervalo máximo es de 7 días.';
      return null;
    }
    case 'once':
      if (!AT_RE.test(f.at)) return 'Indica la fecha y la hora.';
      if (f.enabled && f.at <= localMinute(now)) return 'La fecha y la hora deben estar en el futuro.';
      return null;
  }
}

/** Same wording as the Rust core (`Schedule::describe`). */
export function describeSchedule(s: Schedule): string {
  switch (s.kind) {
    case 'once': {
      const m = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}:\d{2})/.exec(s.at);
      return m ? `una vez el ${m[3]}/${m[2]}/${m[1]} a las ${m[4]}` : 'una vez';
    }
    case 'daily':
      return `todos los días a las ${s.time}`;
    case 'weekly': {
      if (WEEK_DAYS.every((d) => s.days.includes(d.value))) return `todos los días a las ${s.time}`;
      const names = WEEK_DAYS.filter((d) => s.days.includes(d.value)).map((d) => d.label);
      const list = names.length > 1 ? `${names.slice(0, -1).join(', ')} y ${names[names.length - 1]}` : (names[0] ?? '');
      return `cada ${list} a las ${s.time}`;
    }
    case 'interval':
      if (s.minutes === 60) return 'cada hora';
      if (s.minutes % 60 === 0) return `cada ${s.minutes / 60} horas`;
      return `cada ${s.minutes} minutos`;
  }
}

/** Local `YYYY-MM-DDTHH:MM:SS` from the core, shown as `DD/MM/YYYY HH:MM` without any timezone shift. */
export function formatLocal(ts: string | null): string {
  if (ts === null) return '—';
  const m = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}:\d{2})/.exec(ts);
  return m ? `${m[3]}/${m[2]}/${m[1]} ${m[4]}` : ts;
}

const STATUS: Record<string, { label: string; tone: Tone }> = {
  en_curso: { label: 'En curso', tone: 'blue' },
  completada: { label: 'Completada', tone: 'green' },
  fallida: { label: 'Fallida', tone: 'red' },
  detenida: { label: 'Detenida', tone: 'gray' },
  limite: { label: 'Límite alcanzado', tone: 'amber' },
  esperando: { label: 'Esperando tu respuesta', tone: 'amber' },
  perdida: { label: 'Perdida', tone: 'amber' },
};

export function statusLabel(status: string | null): string {
  if (status === null) return 'Sin ejecutar';
  return STATUS[status]?.label ?? status;
}

export function statusTone(status: string | null): Tone {
  return (status !== null && STATUS[status]?.tone) || 'gray';
}
