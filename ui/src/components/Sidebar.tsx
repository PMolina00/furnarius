import { roleLabel } from '../format';
import { currentPath, matchRoute, navSection, ROUTE_PATHS, type RouteName } from '../router';
import { currentUser, healthInfo, isAdmin, logout, servers, systemInfo, templates } from '../state';
import { StatusBadge } from './Badges';
import { IconButton } from './Button';
import { Icon, type IconName } from './Icon';
import { NavLink } from './NavLink';

interface NavItem {
  route: RouteName;
  label: string;
  icon: IconName;
  count?: number;
}

function getNavItems(): NavItem[] {
  const items: NavItem[] = [
    { route: 'servers', label: 'Servidores', icon: 'servers', count: servers.value.length },
    { route: 'templates', label: 'Plantillas', icon: 'templates', count: templates.value.length },
  ];
  if (isAdmin.value) items.push({ route: 'users', label: 'Usuarios', icon: 'users' });
  items.push({ route: 'system', label: 'Sistema', icon: 'system' });
  return items;
}

function getActiveRoute(): string {
  return navSection(matchRoute(currentPath.value));
}

function Brand() {
  return (
    <div className="flex items-center gap-2.5 px-2 pb-4 pt-0.5">
      <span className="grid h-8 w-8 place-items-center rounded-lg bg-accent text-accent-ink">
        <Icon name="nest" />
      </span>
      <div className="leading-tight">
        <p className="text-sm font-bold text-fg">Furnarius</p>
        <p className="font-mono text-[10.5px] text-muted">v{__APP_VERSION__}</p>
      </div>
    </div>
  );
}

function HealthCard() {
  const health = healthInfo.value;
  const docker = systemInfo.value?.docker;
  const dockerConnected = docker?.connected ?? false;

  return (
    <div className="mb-2 grid gap-2 rounded-card border border-line-soft p-2.5 text-xs">
      <div className="flex items-center justify-between gap-2">
        <span className="text-muted">Daemon</span>
        {health ? (
          <StatusBadge tone={health.status === 'healthy' ? 'ok' : 'warn'} label={health.status === 'healthy' ? 'En línea' : 'Degradado'} />
        ) : (
          <StatusBadge tone="err" label="Sin respuesta" />
        )}
      </div>
      <div className="flex items-center justify-between gap-2">
        <span className="text-muted">Docker</span>
        <span className={`truncate font-mono text-[11px] ${dockerConnected ? 'text-ok' : 'text-warn'}`}>
          {dockerConnected ? `v${docker?.version ?? '?'}` : 'sin conexión'}
        </span>
      </div>
    </div>
  );
}

function UserRow() {
  const user = currentUser.value;
  const active = getActiveRoute() === 'account';
  if (!user) return null;

  return (
    <div className="flex items-center gap-1 rounded-field">
      <NavLink
        to={ROUTE_PATHS.account}
        active={active}
        ariaLabel="Mi cuenta"
        className={`flex min-w-0 flex-1 items-center gap-2.5 rounded-field px-2 py-1.5 transition hover:bg-raised ${active ? 'bg-raised' : ''}`}
      >
        <span className="grid h-7 w-7 flex-none place-items-center rounded-full bg-line text-[10.5px] font-bold uppercase text-fg-2">
          {user.username.slice(0, 2)}
        </span>
        <span className="min-w-0 leading-tight">
          <span className="block truncate text-[13px] font-semibold text-fg">{user.username}</span>
          <span className="block text-[11px] text-muted">{roleLabel(user.role)}</span>
        </span>
      </NavLink>
      <IconButton icon="logout" label="Cerrar sesión" onClick={logout} />
    </div>
  );
}

export function Sidebar() {
  const activeRoute = getActiveRoute();

  return (
    <nav aria-label="Principal" className="hidden w-[220px] flex-none flex-col gap-0.5 border-r border-line-soft bg-sunken px-2.5 py-3.5 md:flex">
      <Brand />
      {getNavItems().map((item) => {
        const active = activeRoute === item.route;
        return (
          <NavLink
            key={item.route}
            to={ROUTE_PATHS[item.route]}
            active={active}
            className={`flex h-9 items-center gap-2.5 rounded-field px-2.5 text-[13px] font-medium transition ${
              active ? 'bg-raised text-fg shadow-[inset_2px_0_0_rgb(var(--accent))]' : 'text-fg-2/80 hover:bg-raised/60 hover:text-fg'
            }`}
          >
            <Icon name={item.icon} />
            {item.label}
            {item.count !== undefined && <span className="ml-auto font-mono text-[10.5px] text-muted">{item.count}</span>}
          </NavLink>
        );
      })}
      <div className="flex-1" />
      <HealthCard />
      <UserRow />
    </nav>
  );
}

export function MobileNav() {
  const activeRoute = getActiveRoute();
  const items: NavItem[] = [...getNavItems(), { route: 'account', label: 'Cuenta', icon: 'key' }];

  return (
    <nav
      aria-label="Principal"
      className="fixed inset-x-0 bottom-0 z-40 grid border-t border-line-soft bg-sunken pb-[env(safe-area-inset-bottom)] md:hidden"
      style={{ gridTemplateColumns: `repeat(${items.length}, minmax(0, 1fr))` }}
    >
      {items.map((item) => {
        const active = activeRoute === item.route;
        return (
          <NavLink
            key={item.route}
            to={ROUTE_PATHS[item.route]}
            active={active}
            className={`flex h-16 flex-col items-center justify-center gap-1 text-[10.5px] font-semibold ${active ? 'text-accent' : 'text-muted'}`}
          >
            <Icon name={item.icon} className="h-5 w-5" />
            {item.label}
          </NavLink>
        );
      })}
    </nav>
  );
}
