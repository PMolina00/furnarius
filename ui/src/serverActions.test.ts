import { afterEach, describe, expect, it, vi } from 'vitest';

// serverActions pulls in the shared state, which reads the stored token at import time.
async function loadDeletionToast() {
  vi.resetModules();
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => undefined, removeItem: () => undefined });
  // Fresh modules start in the browser language; the expected strings below are the Spanish ones.
  (await import('./i18n')).locale.value = 'es';
  return (await import('./serverActions')).deletionToast;
}

describe('deletionToast', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('confirms that the world data was deleted', async () => {
    const deletionToast = await loadDeletionToast();
    expect(deletionToast(true, true)).toEqual({ title: 'Servidor y datos del mundo eliminados' });
  });

  it('explains when the requested data deletion found nothing to delete', async () => {
    const deletionToast = await loadDeletionToast();
    expect(deletionToast(true, false)).toEqual({
      title: 'Servidor eliminado',
      detail: 'No se encontraron datos del mundo que borrar: el contenedor ya no existía.',
    });
  });

  it('stays plain when the data was not requested', async () => {
    const deletionToast = await loadDeletionToast();
    expect(deletionToast(false, false)).toEqual({ title: 'Servidor eliminado' });
    expect(deletionToast(false, true)).toEqual({ title: 'Servidor eliminado' });
  });
});
