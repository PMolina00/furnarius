import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  dismissToast,
  pendingConfirmation,
  requestConfirmation,
  settleConfirmation,
  showToast,
  toasts,
} from './feedback';

afterEach(() => {
  toasts.value = [];
  pendingConfirmation.value = null;
  vi.useRealTimers();
});

describe('toasts', () => {
  it('queues and dismisses toasts', () => {
    showToast('success', 'Servidor iniciado', 'Survival');
    expect(toasts.value).toHaveLength(1);
    dismissToast(toasts.value[0].id);
    expect(toasts.value).toHaveLength(0);
  });

  it('expires toasts on their own', () => {
    vi.useFakeTimers();
    showToast('info', 'Hola');
    vi.advanceTimersByTime(5000);
    expect(toasts.value).toHaveLength(0);
  });
});

describe('requestConfirmation', () => {
  const request = { title: '¿Eliminar?', message: 'Seguro', confirmLabel: 'Eliminar' };

  it('resolves with the user decision', async () => {
    const answer = requestConfirmation(request);
    expect(pendingConfirmation.value?.title).toBe('¿Eliminar?');
    settleConfirmation(true);
    await expect(answer).resolves.toBe(true);
    expect(pendingConfirmation.value).toBeNull();
  });

  it('cancels a previous request when a new one arrives', async () => {
    const first = requestConfirmation(request);
    const second = requestConfirmation({ ...request, title: 'Otro' });
    await expect(first).resolves.toBe(false);
    settleConfirmation(false);
    await expect(second).resolves.toBe(false);
  });
});
