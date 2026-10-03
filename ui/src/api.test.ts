import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError, api } from './api';

const TOKEN_KEY = 'hornero_auth_token';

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
