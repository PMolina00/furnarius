import { signal } from '@preact/signals';

export type RouteName = 'servers' | 'templates' | 'users' | 'account' | 'system';
export type Route = { name: RouteName } | { name: 'not-found' };

export const ROUTE_PATHS: Record<RouteName, string> = {
  servers: '/servidores',
  templates: '/plantillas',
  users: '/usuarios',
  account: '/cuenta',
  system: '/sistema',
};

const ROUTE_BY_PATH = new Map(
  (Object.entries(ROUTE_PATHS) as [RouteName, string][]).map(([name, path]) => [path, name]),
);

export function matchRoute(pathname: string): Route {
  const normalized = pathname.replace(/\/+$/, '') || '/';
  if (normalized === '/') return { name: 'servers' };
  const name = ROUTE_BY_PATH.get(normalized);
  return name ? { name } : { name: 'not-found' };
}

export const currentPath = signal<string>(
  typeof window === 'undefined' ? '/' : window.location.pathname,
);

export function navigate(path: string): void {
  if (path === currentPath.value) return;
  window.history.pushState(null, '', path);
  currentPath.value = path;
}

export function startRouter(): () => void {
  const syncWithLocation = () => {
    currentPath.value = window.location.pathname;
  };
  window.addEventListener('popstate', syncWithLocation);
  return () => window.removeEventListener('popstate', syncWithLocation);
}
