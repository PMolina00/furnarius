import { signal } from '@preact/signals';

export type RouteName = 'servers' | 'templates' | 'users' | 'account' | 'system';
export type Route = { name: RouteName } | { name: 'server-detail'; uuid: string } | { name: 'not-found' };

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

const SERVER_DETAIL_PREFIX = `${ROUTE_PATHS.servers}/`;

export function serverDetailPath(uuid: string): string {
  return `${SERVER_DETAIL_PREFIX}${encodeURIComponent(uuid)}`;
}

function matchServerDetail(normalizedPath: string): Route {
  const segment = normalizedPath.slice(SERVER_DETAIL_PREFIX.length);
  if (!segment || segment.includes('/')) return { name: 'not-found' };
  try {
    return { name: 'server-detail', uuid: decodeURIComponent(segment) };
  } catch {
    // Malformed percent-encoding (a hand-edited URL) is just an unknown page.
    return { name: 'not-found' };
  }
}

export function matchRoute(pathname: string): Route {
  const normalized = pathname.replace(/\/+$/, '') || '/';
  if (normalized === '/') return { name: 'servers' };
  if (normalized.startsWith(SERVER_DETAIL_PREFIX)) return matchServerDetail(normalized);
  const name = ROUTE_BY_PATH.get(normalized);
  return name ? { name } : { name: 'not-found' };
}

/** Sidebar section a route belongs to: a server's detail page keeps "Servidores" active. */
export function navSection(route: Route): RouteName | 'not-found' {
  return route.name === 'server-detail' ? 'servers' : route.name;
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
