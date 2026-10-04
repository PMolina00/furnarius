import { afterEach, describe, expect, it, vi } from 'vitest';
import {
  dismissToast,
  pendingConfirmation,
  requestConfirmation,
  requestConfirmationWithOption,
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

describe('requestConfirmationWithOption', () => {
  const request = {
    title: '¿Eliminar?',
    message: 'Seguro',
    confirmLabel: 'Eliminar',
    option: { label: 'Borrar datos', warning: 'Permanente' },
  };

  it('resolves with the decision and the option state', async () => {
    const answer = requestConfirmationWithOption(request);
    expect(pendingConfirmation.value?.option?.label).toBe('Borrar datos');
    settleConfirmation(true, true);
    await expect(answer).resolves.toEqual({ confirmed: true, optionChecked: true });
  });

  it('keeps requestConfirmation resolving booleans', async () => {
    const accepted = requestConfirmation(request);
    settleConfirmation(true, true);
    await expect(accepted).resolves.toBe(true);
    const rejected = requestConfirmation(request);
    settleConfirmation(false);
    await expect(rejected).resolves.toBe(false);
  });

  it('settles a replaced request as cancelled without the option', async () => {
    const first = requestConfirmationWithOption(request);
    const second = requestConfirmationWithOption(request);
    await expect(first).resolves.toEqual({ confirmed: false, optionChecked: false });
    settleConfirmation(false);
    await second;
  });
});
