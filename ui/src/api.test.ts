import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError, api, onSessionExpired } from './api';

const TOKEN_KEY = 'furnarius_auth_token';

function jsonResponse(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
}

function memoryStorage(initial: Record<string, string>): Pick<Storage, 'getItem' | 'setItem' | 'removeItem'> {
  const items = new Map(Object.entries(initial));
  return {
    getItem: (key) => items.get(key) ?? null,
    setItem: (key, value) => void items.set(key, value),
    removeItem: (key) => void items.delete(key),
  };
}

describe('api.createConsoleTicket', () => {
  beforeEach(() => {
    vi.stubGlobal('localStorage', memoryStorage({ [TOKEN_KEY]: 'session-jwt' }));
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('posts to the encoded ticket endpoint with the session in the Authorization header', async () => {
    const fetchMock = vi.fn(async (_path: string, _init?: RequestInit) => jsonResponse(200, { ticket: 't', expires_in: 30 }));
    vi.stubGlobal('fetch', fetchMock);

    await expect(api.createConsoleTicket('u 1')).resolves.toEqual({ ticket: 't', expires_in: 30 });

    expect(fetchMock).toHaveBeenCalledTimes(1);
    const [path, init] = fetchMock.mock.calls[0] ?? [];
    expect(path).toBe('/api/servers/u%201/console/ticket');
    expect(init?.method).toBe('POST');
    expect(new Headers(init?.headers).get('Authorization')).toBe('Bearer session-jwt');
  });

  it('rejects with an ApiError that carries the HTTP status and the server message', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn(async () => jsonResponse(404, { success: false, error: "Server 'x' not found" })),
    );

    const failure: unknown = await api.createConsoleTicket('x').catch((error: unknown) => error);

    expect(failure).toBeInstanceOf(ApiError);
    expect(failure).toBeInstanceOf(Error);
    expect(failure).toMatchObject({ status: 404, message: "Server 'x' not found" });
  });
});

describe('session expiry', () => {
  afterEach(() => {
    onSessionExpired(null);
    vi.unstubAllGlobals();
  });

  it('T11 a 401 on an authenticated request clears the token, notifies once and rejects with ApiError', async () => {
    const storage = memoryStorage({ [TOKEN_KEY]: 'old-jwt' });
    vi.stubGlobal('localStorage', storage);
    vi.stubGlobal('fetch', vi.fn(async () => jsonResponse(401, { error: 'Unauthorized' })));
    const handler = vi.fn();
    onSessionExpired(handler);

    const failure: unknown = await api.getServers().catch((error: unknown) => error);

    expect(handler).toHaveBeenCalledTimes(1);
    expect(storage.getItem(TOKEN_KEY)).toBeNull();
    expect(failure).toBeInstanceOf(ApiError);
    expect(failure).toMatchObject({ status: 401 });
  });

  it('T12 a 401 without a token (failed login) does not notify', async () => {
    vi.stubGlobal('localStorage', memoryStorage({}));
    vi.stubGlobal('fetch', vi.fn(async () => jsonResponse(401, { error: 'Invalid credentials' })));
    const handler = vi.fn();
    onSessionExpired(handler);

    await expect(api.login({ username: 'a', password: 'b' })).rejects.toBeInstanceOf(ApiError);

    expect(handler).not.toHaveBeenCalled();
  });

  it('T13 a 403 keeps the token and does not notify', async () => {
    const storage = memoryStorage({ [TOKEN_KEY]: 'jwt' });
    vi.stubGlobal('localStorage', storage);
    vi.stubGlobal('fetch', vi.fn(async () => jsonResponse(403, { error: 'Forbidden' })));
    const handler = vi.fn();
    onSessionExpired(handler);

    await expect(api.getServers()).rejects.toMatchObject({ status: 403 });

    expect(handler).not.toHaveBeenCalled();
    expect(storage.getItem(TOKEN_KEY)).toBe('jwt');
  });
});

describe('api path encoding', () => {
  beforeEach(() => {
    vi.stubGlobal('localStorage', memoryStorage({ [TOKEN_KEY]: 'session-jwt' }));
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  async function requestedPath(call: () => Promise<unknown>): Promise<string> {
    const fetchMock = vi.fn(async (_path: string, _init?: RequestInit) => jsonResponse(200, {}));
    vi.stubGlobal('fetch', fetchMock);
    await call();
    return String(fetchMock.mock.calls[0]?.[0]);
  }

  it('T18: encodes the template id', async () => {
    await expect(requestedPath(() => api.getTemplate('a/b c?'))).resolves.toBe('/api/templates/a%2Fb%20c%3F');
  });

  it.each([
    ['getServer', (id: string) => api.getServer(id)],
    ['startServer', (id: string) => api.startServer(id)],
    ['stopServer', (id: string) => api.stopServer(id)],
    ['restartServer', (id: string) => api.restartServer(id)],
    ['deleteServer', (id: string) => api.deleteServer(id, false)],
  ])('T19: %s encodes the server uuid', async (_name, call) => {
    const path = await requestedPath(() => call('x/../y'));
    expect(path).toContain('x%2F..%2Fy');
  });

  it('T16: deleteServer asks for the world data only when requested', async () => {
    await expect(requestedPath(() => api.deleteServer('a b', true))).resolves.toBe('/api/servers/a%20b?delete_data=true');
    await expect(requestedPath(() => api.deleteServer('a b', false))).resolves.toBe('/api/servers/a%20b');
  });
});
