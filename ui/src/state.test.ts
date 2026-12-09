import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { UserInfo } from './types';

const TOKEN_KEY = 'furnarius_auth_token';

function memoryStorage(initial: Record<string, string>): Pick<Storage, 'getItem' | 'setItem' | 'removeItem'> {
  const items = new Map(Object.entries(initial));
  return {
    getItem: (key) => items.get(key) ?? null,
    setItem: (key, value) => void items.set(key, value),
    removeItem: (key) => void items.delete(key),
  };
}

// The state module reads the stored token and registers the expiry handler at import time, so every test
// loads a fresh copy after stubbing the browser globals.
async function loadLoggedInState() {
  vi.resetModules();
  vi.stubGlobal('localStorage', memoryStorage({ [TOKEN_KEY]: 'jwt' }));
  vi.stubGlobal(
    'fetch',
    vi.fn(async () => new Response(JSON.stringify({ error: 'Unauthorized' }), { status: 401 })),
  );
  // Fresh modules start in the browser language; the expected strings below are the Spanish ones.
  (await import('./i18n')).locale.value = 'es';
  const state = await import('./state');
  const feedback = await import('./feedback');
  const user: UserInfo = { id: 1, username: 'admin', role: 'admin' };
  state.currentUser.value = user;
  return { state, feedback };
}

describe('session expiry', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    // The refresh helpers log the failed requests; that output is expected here.
    vi.spyOn(console, 'error').mockImplementation(() => undefined);
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it('a 401 from any request returns to the login screen (C03-B1 regression)', async () => {
    const { state } = await loadLoggedInState();

    await state.refreshServers();

    expect(state.authToken.value).toBeNull();
    expect(state.currentUser.value).toBeNull();
  });

  it('parallel 401 responses raise a single expiry toast', async () => {
    const { state, feedback } = await loadLoggedInState();

    await Promise.all([state.refreshServers(), state.refreshServers(), state.refreshTemplates()]);

    const expired = feedback.toasts.value.filter((toast) => toast.title === 'Sesión expirada');
    expect(expired).toHaveLength(1);
  });
});
