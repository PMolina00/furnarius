import {
  ConsoleTicket,
  CreateServerPayload,
  GameServer,
  GameTemplate,
  HealthInfo,
  LoginResponse,
  ResolvedTemplateView,
  SystemInfo,
  UpdateResourcesPayload,
  UserInfo,
} from './types';

const TOKEN_KEY = 'furnarius_auth_token';

export const getStoredToken = (): string | null => {
  return localStorage.getItem(TOKEN_KEY);
};

export const setStoredToken = (token: string | null): void => {
  if (token) {
    localStorage.setItem(TOKEN_KEY, token);
  } else {
    localStorage.removeItem(TOKEN_KEY);
  }
};

/** Error from the API with its HTTP status, so callers can tell permanent failures from transient ones. */
export class ApiError extends Error {
  readonly status: number;

  constructor(message: string, status: number) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
  }
}

let sessionExpiredHandler: (() => void) | null = null;

/** Registers the single reaction to an expired session; `api` cannot import the state module (it imports `api`). */
export function onSessionExpired(handler: (() => void) | null): void {
  sessionExpiredHandler = handler;
}

async function request<T>(path: string, options: RequestInit = {}): Promise<T> {
  const token = getStoredToken();
  const headers = new Headers(options.headers || {});

  headers.set('Content-Type', 'application/json');
  if (token) {
    headers.set('Authorization', `Bearer ${token}`);
  }

  const response = await fetch(path, {
    ...options,
    headers,
  });

  if (response.status === 401) {
    setStoredToken(null);
    // A 401 without a token is a failed login, not an expired session.
    if (token) sessionExpiredHandler?.();
  }

  if (!response.ok) {
    const errorData = await response.json().catch(() => ({ error: response.statusText }));
    throw new ApiError(errorData.error || `HTTP error ${response.status}`, response.status);
  }

  return response.json();
}

export const api = {
  // System & Health
  getSystemInfo: () => request<SystemInfo>('/api/system'),
  getHealth: () => request<HealthInfo>('/api/health'),

  // Auth
  login: (credentials: { username: string; password: string }) =>
    request<LoginResponse>('/api/auth/login', {
      method: 'POST',
      body: JSON.stringify(credentials),
    }),
  getMe: () => request<UserInfo>('/api/auth/me'),

  // Templates
  getTemplates: () => request<GameTemplate[]>('/api/templates'),
  getTemplate: (id: string) => request<ResolvedTemplateView>(`/api/templates/${encodeURIComponent(id)}`),

  // Servers
  getServers: () => request<GameServer[]>('/api/servers'),
  getServer: (uuid: string) => request<GameServer>(`/api/servers/${encodeURIComponent(uuid)}`),
  createServer: (payload: CreateServerPayload) =>
    request<GameServer>('/api/servers', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  updateServerResources: (uuid: string, payload: UpdateResourcesPayload) =>
    request<GameServer>(`/api/servers/${encodeURIComponent(uuid)}`, {
      method: 'PATCH',
      body: JSON.stringify(payload),
    }),
  startServer: (uuid: string) =>
    request<{ success: boolean; status: string }>(`/api/servers/${encodeURIComponent(uuid)}/start`, { method: 'POST' }),
  stopServer: (uuid: string) =>
    request<{ success: boolean; status: string }>(`/api/servers/${encodeURIComponent(uuid)}/stop`, { method: 'POST' }),
  restartServer: (uuid: string) =>
    request<{ success: boolean; status: string }>(`/api/servers/${encodeURIComponent(uuid)}/restart`, { method: 'POST' }),
  deleteServer: (uuid: string, deleteData: boolean) =>
    request<{ success: boolean; deleted: string; data_deleted: boolean }>(
      `/api/servers/${encodeURIComponent(uuid)}${deleteData ? '?delete_data=true' : ''}`,
      { method: 'DELETE' },
    ),
  createConsoleTicket: (uuid: string) =>
    request<ConsoleTicket>(`/api/servers/${encodeURIComponent(uuid)}/console/ticket`, { method: 'POST' }),

  // User Management
  getUsers: () => request<import('./types').UserListItem[]>('/api/users'),
  createUser: (payload: { username: string; password: string; role: string }) =>
    request<import('./types').UserListItem>('/api/users', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  changePassword: (userId: number, payload: { current_password?: string; new_password: string }) =>
    request<{ success: boolean; message: string }>(`/api/users/${userId}/password`, {
      method: 'PUT',
      body: JSON.stringify(payload),
    }),
  deleteUser: (userId: number) =>
    request<{ success: boolean; message: string }>(`/api/users/${userId}`, {
      method: 'DELETE',
    }),
};
