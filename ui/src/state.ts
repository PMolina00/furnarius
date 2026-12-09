import { computed, signal } from '@preact/signals';
import { api, getStoredToken, onSessionExpired, setStoredToken } from './api';
import { showToast } from './feedback';
import { msg } from './i18n';
import type { ServerAction } from './serverStatus';
import type {
  GameServer,
  GameTemplate,
  HealthInfo,
  SystemInfo,
  UserInfo,
  UserListItem,
} from './types';

// Session
export const authToken = signal<string | null>(getStoredToken());
export const currentUser = signal<UserInfo | null>(null);
export const isAdmin = computed(() => currentUser.value?.role === 'admin');
export const isBootstrapping = signal<boolean>(true);

// Host
export const systemInfo = signal<SystemInfo | null>(null);
export const healthInfo = signal<HealthInfo | null>(null);

// Servers, templates and users
export const servers = signal<GameServer[]>([]);
export const templates = signal<GameTemplate[]>([]);
export const templatesById = computed(
  () => new Map(templates.value.map((template) => [template.id, template])),
);
export const isLoadingServers = signal<boolean>(false);
export const pendingActions = signal<Record<string, ServerAction>>({});
export const usersList = signal<UserListItem[]>([]);

// Overlays
export const deployRequest = signal<{ templateId?: string } | null>(null);
export const consoleActiveServer = signal<GameServer | null>(null);
export const resourcesActiveServer = signal<GameServer | null>(null);

export function openDeployModal(templateId?: string): void {
  deployRequest.value = { templateId };
}

export function closeDeployModal(): void {
  deployRequest.value = null;
}

export async function refreshSystem(): Promise<void> {
  const [system, health] = await Promise.all([
    api.getSystemInfo().catch(() => null),
    api.getHealth().catch(() => null),
  ]);
  systemInfo.value = system;
  healthInfo.value = health;
}

export async function initApp(): Promise<void> {
  try {
    if (authToken.value) {
      try {
        currentUser.value = await api.getMe();
        await Promise.all([refreshSystem(), refreshServers(), refreshTemplates()]);
      } catch {
        logout();
      }
    }
  } finally {
    isBootstrapping.value = false;
  }
}

export async function loginSuccess(token: string, user: UserInfo): Promise<void> {
  authToken.value = token;
  setStoredToken(token);
  currentUser.value = user;
  await Promise.all([refreshSystem(), refreshServers(), refreshTemplates()]);
}

export function logout(): void {
  authToken.value = null;
  currentUser.value = null;
  setStoredToken(null);
  servers.value = [];
  usersList.value = [];
  systemInfo.value = null;
  healthInfo.value = null;
  templates.value = [];
  consoleActiveServer.value = null;
  resourcesActiveServer.value = null;
  deployRequest.value = null;
}

function expireSession(): void {
  // Parallel requests can all answer 401; only the first one still sees a session to end.
  if (!authToken.value) return;
  logout();
  showToast('error', msg().session.expiredTitle, msg().session.expiredDetail);
}

onSessionExpired(expireSession);

export async function refreshServers(): Promise<void> {
  if (!authToken.value) return;
  isLoadingServers.value = true;
  try {
    servers.value = await api.getServers();
  } catch (err) {
    console.error('Failed to load servers:', err);
  } finally {
    isLoadingServers.value = false;
  }
}

export async function refreshTemplates(): Promise<void> {
  try {
    templates.value = await api.getTemplates();
  } catch (err) {
    console.error('Failed to load templates:', err);
  }
}

export async function refreshUsers(): Promise<void> {
  if (!isAdmin.value) return;
  try {
    usersList.value = await api.getUsers();
  } catch (err) {
    console.error('Failed to load users:', err);
  }
}
