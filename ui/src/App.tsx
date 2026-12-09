import { useEffect } from 'preact/hooks';
import { Spinner } from './components/Button';
import { ConfirmDialog } from './components/ConfirmDialog';
import { ConsoleModal } from './components/ConsoleModal';
import { DeployModal } from './components/DeployModal';
import { EditResourcesModal } from './components/EditResourcesModal';
import { EmptyState } from './components/EmptyState';
import { NavLink } from './components/NavLink';
import { MobileNav, Sidebar } from './components/Sidebar';
import { Toaster } from './components/Toaster';
import { msg } from './i18n';
import { AccountPage } from './pages/AccountPage';
import { LoginPage } from './pages/LoginPage';
import { ServerDetailPage } from './pages/ServerDetailPage';
import { ServersPage } from './pages/ServersPage';
import { SystemPage } from './pages/SystemPage';
import { TemplatesPage } from './pages/TemplatesPage';
import { UsersPage } from './pages/UsersPage';
import { currentPath, matchRoute, type Route, ROUTE_PATHS, startRouter } from './router';
import { currentUser, initApp, isBootstrapping } from './state';

function NotFoundPage() {
  const m = msg().app;
  return (
    <EmptyState icon="alert" title={m.notFoundTitle} description={m.notFoundDescription}>
      <NavLink to={ROUTE_PATHS.servers} className="text-[13px] font-semibold text-accent hover:underline">
        {m.goToServers}
      </NavLink>
    </EmptyState>
  );
}

function RouteView({ route }: { route: Route }) {
  switch (route.name) {
    case 'servers':
      return <ServersPage />;
    case 'server-detail':
      return <ServerDetailPage uuid={route.uuid} />;
    case 'templates':
      return <TemplatesPage />;
    case 'users':
      return <UsersPage />;
    case 'account':
      return <AccountPage />;
    case 'system':
      return <SystemPage />;
    case 'not-found':
      return <NotFoundPage />;
  }
}

export function App() {
  useEffect(() => {
    initApp();
    return startRouter();
  }, []);

  if (isBootstrapping.value) {
    return (
      <div className="grid min-h-dvh place-items-center text-muted">
        <Spinner className="h-5 w-5" />
      </div>
    );
  }

  if (!currentUser.value) {
    return (
      <>
        <LoginPage />
        <Toaster />
      </>
    );
  }

  return (
    <div className="flex h-dvh overflow-hidden">
      <Sidebar />
      <main className="flex min-w-0 flex-1 flex-col overflow-y-auto pb-16 md:pb-0">
        <RouteView route={matchRoute(currentPath.value)} />
      </main>
      <MobileNav />
      <DeployModal />
      <ConsoleModal />
      <EditResourcesModal />
      <ConfirmDialog />
      <Toaster />
    </div>
  );
}
