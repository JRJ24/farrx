import type { MemoryItem } from '../shared/types';

export const MEMORY_MAX_CHARS = 500;

/**
 * Early, friendly check; Rust validates again and also refuses passwords, keys and card numbers.
 * Returns a Spanish message or null.
 */
export function validateMemoryText(text: string): string | null {
  const t = text.trim();
  if (t === '') return 'La memoria no puede estar vacía.';
  if ([...t].length > MEMORY_MAX_CHARS) return `La memoria es demasiado larga (máximo ${MEMORY_MAX_CHARS} caracteres).`;
  return null;
}

export function memorySourceLabel(source: MemoryItem['source']): string {
  return source === 'agent' ? 'La guardó Farrx' : 'La añadiste tú';
}
