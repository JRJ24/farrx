/** Normalizes anything thrown by invoke() into a Spanish, user-facing string. */
export function errorMessage(e: unknown): string {
  if (typeof e === 'string' && e.trim() !== '') return e;
  if (e instanceof Error) {
    if (e instanceof TypeError || /__TAURI|invoke/i.test(e.message)) {
      return 'No se pudo comunicar con el núcleo de Farrx.';
    }
    if (e.message.trim() !== '') return e.message;
  }
  if (e && typeof e === 'object' && 'message' in e) {
    const m = (e as { message: unknown }).message;
    if (typeof m === 'string' && m.trim() !== '') return m;
  }
  return 'Ocurrió un error inesperado.';
}
