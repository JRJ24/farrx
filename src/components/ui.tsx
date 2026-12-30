import type { ReactNode } from 'react';

const base =
  'rounded-md px-3 py-1.5 text-sm font-medium focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-blue-500 disabled:cursor-not-allowed disabled:opacity-50';
export const btnPrimary = `${base} bg-blue-600 text-white hover:bg-blue-700`;
export const btnSecondary = `${base} border border-zinc-300 hover:bg-zinc-100 dark:border-zinc-600 dark:hover:bg-zinc-800`;
export const btnDanger = `${base} bg-red-600 text-white hover:bg-red-700`;
export const inputCls =
  'w-full rounded-md border border-zinc-300 bg-white px-2 py-1.5 text-sm focus-visible:outline-2 focus-visible:outline-blue-500 dark:border-zinc-600 dark:bg-zinc-900';

export type Tone = 'gray' | 'green' | 'blue' | 'amber' | 'red';
const tones: Record<Tone, string> = {
  gray: 'bg-zinc-200 text-zinc-800 dark:bg-zinc-700 dark:text-zinc-100',
  green: 'bg-green-100 text-green-800 dark:bg-green-900 dark:text-green-100',
  blue: 'bg-blue-100 text-blue-800 dark:bg-blue-900 dark:text-blue-100',
  amber: 'bg-amber-100 text-amber-900 dark:bg-amber-900 dark:text-amber-100',
  red: 'bg-red-100 text-red-800 dark:bg-red-900 dark:text-red-100',
};

export function Badge({ tone, children }: { tone: Tone; children: ReactNode }) {
  return (
    <span className={`inline-block rounded px-1.5 py-0.5 text-xs font-medium ${tones[tone]}`}>
      {children}
    </span>
  );
}

export function Alert({ tone = 'red', children }: { tone?: 'red' | 'amber' | 'blue' | 'green'; children: ReactNode }) {
  return (
    <div role={tone === 'red' ? 'alert' : 'status'} className={`rounded-md px-3 py-2 text-sm ${tones[tone]}`}>
      {children}
    </div>
  );
}

export function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="mb-4">
      <h2 className="mb-2 text-sm font-semibold">{title}</h2>
      {children}
    </section>
  );
}
