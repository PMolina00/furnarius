import { useEffect, useState } from 'preact/hooks';
import { StatusBadge } from '../components/Badges';
import { Button } from '../components/Button';
import { ConsoleToolbar, ConsoleView } from '../components/ConsolePanel';
import { EmptyState } from '../components/EmptyState';
import { Icon } from '../components/Icon';
import { InfoCard, InfoRow } from '../components/InfoCard';
import { NavLink } from '../components/NavLink';
import { PageHeader } from '../components/PageHeader';
import { ResourcesEditorBody, useResourcesEditor } from '../components/ResourcesEditor';
import { TabPanel, Tabs } from '../components/Tabs';
import { useConsoleSession } from '../consoleSession';
import { cpuPriorityLabel, emulationLabel, formatDate, formatMemory, serverHostPorts } from '../format';
import { navigate, ROUTE_PATHS } from '../router';
import { runServerAction } from '../serverActions';
import { exitCodeLabel, resolveServerStatus } from '../serverStatus';
import { isAdmin, isLoadingServers, pendingActions, refreshServers, servers, templatesById } from '../state';
import type { GameServer } from '../types';

type DetailTab = 'resumen' | 'consola' | 'recursos';

const TABS: { id: DetailTab; label: string }[] = [
  { id: 'resumen', label: 'Resumen' },
  { id: 'consola', label: 'Consola' },
  { id: 'recursos', label: 'Recursos' },
];

const TABS_ID = 'server-detail';

function BackLink() {
  return (
    <NavLink
      to={ROUTE_PATHS.servers}
      ariaLabel="Volver a Servidores"
      className="grid h-8 w-8 place-items-center rounded-field text-fg-2 transition hover:bg-raised hover:text-fg"
    >
      <Icon name="servers" />
    </NavLink>
  );
}

function ServerNotFound() {
  return (
    <EmptyState icon="alert" title="Servidor no encontrado" description="Puede que se haya eliminado o que el enlace sea incorrecto.">
      <NavLink to={ROUTE_PATHS.servers} className="text-[13px] font-semibold text-accent hover:underline">
        Volver a Servidores
      </NavLink>
    </EmptyState>
  );
}

function SummaryTab({ server }: { server: GameServer }) {
  const template = templatesById.value.get(server.template_id);
  const status = resolveServerStatus(server, pendingActions.value[server.uuid]);
  const hostPorts = serverHostPorts(server, template?.ports[0]?.protocol);

  return (
    <div className="grid gap-3 p-4 md:px-6 md:py-5 lg:grid-cols-3">
      <InfoCard title="Estado" icon="info">
        <InfoRow label="Estado">
          <StatusBadge tone={status.tone} label={status.label} />
        </InfoRow>
        <InfoRow label="Último código de salida">{exitCodeLabel(server)}</InfoRow>
        <InfoRow label="Ejecución">{server.is_emulated ? emulationLabel(server.emulation_layer) : 'Nativo'}</InfoRow>
      </InfoCard>
      <InfoCard title="Recursos" icon="sliders">
        <InfoRow label="Puertos">
          {hostPorts.map(({ port, protocol }) => (protocol ? `:${port}/${protocol}` : `:${port}`)).join(' · ')}
        </InfoRow>
        <InfoRow label="RAM">{formatMemory(server.memory_mb)}</InfoRow>
        <InfoRow label="CPU">
          {cpuPriorityLabel(server.cpu_shares)} · {server.cpu_shares}
        </InfoRow>
      </InfoCard>
      <InfoCard title="Instancia" icon="box">
        <InfoRow label="Plantilla">{template?.name ?? server.template_id}</InfoRow>
        <InfoRow label="UUID">{server.uuid}</InfoRow>
        <InfoRow label="Creado">{formatDate(server.created_at)}</InfoRow>
      </InfoCard>
    </div>
  );
}

// Mounted only while the tab is selected, so leaving the tab closes the socket.
function ConsoleTab({ server }: { server: GameServer }) {
  const session = useConsoleSession(server.uuid, server.name, () => void refreshServers());
  return (
    <div>
      <div className="flex items-center gap-2 border-b border-line-soft px-4 py-2 md:px-6">
        <ConsoleToolbar session={session} />
      </div>
      <ConsoleView session={session} heightClass="h-[55vh]" />
    </div>
  );
}

function ResourcesTab({ server }: { server: GameServer }) {
  const editor = useResourcesEditor(server);
  return (
    <form onSubmit={editor.submit} className="flex max-w-xl flex-col gap-4 p-4 md:px-6 md:py-5" noValidate>
      <ResourcesEditorBody editor={editor} idPrefix="detail" />
      <div>
        <Button variant="primary" type="submit" busy={editor.saving} disabled={editor.saving || !editor.changes}>
          Guardar
        </Button>
      </div>
    </form>
  );
}

function ServerActions({ server }: { server: GameServer }) {
  const status = resolveServerStatus(server, pendingActions.value[server.uuid]);
  const run = async (action: 'start' | 'stop' | 'restart' | 'delete') => {
    await runServerAction(server, action);
    // The delete flow can be cancelled in the confirmation dialog; only leave when the server is gone.
    if (action === 'delete' && !servers.value.some((candidate) => candidate.uuid === server.uuid)) {
      navigate(ROUTE_PATHS.servers);
    }
  };

  return (
    <>
      {server.running ? (
        <>
          <Button icon="stop" disabled={status.busy} onClick={() => run('stop')}>
            Detener
          </Button>
          <Button icon="restart" disabled={status.busy} onClick={() => run('restart')}>
            Reiniciar
          </Button>
        </>
      ) : (
        <Button variant="primary" icon="play" disabled={status.busy} onClick={() => run('start')}>
          Iniciar
        </Button>
      )}
      {/* Mirrors the server-side DeleteServer permission (admins only); hiding it is UX, the API enforces it. */}
      {isAdmin.value && (
        <Button variant="danger" icon="trash" disabled={status.busy} onClick={() => run('delete')}>
          Eliminar
        </Button>
      )}
    </>
  );
}

export function ServerDetailPage({ uuid }: { uuid: string }) {
  const [tab, setTab] = useState<DetailTab>('resumen');
  const server = servers.value.find((candidate) => candidate.uuid === uuid);
  const template = server ? templatesById.value.get(server.template_id) : undefined;

  // The list is only loaded at login; a direct load or a reload may land here with stale or empty data.
  useEffect(() => {
    void refreshServers();
  }, [uuid]);

  if (!server) {
    return isLoadingServers.value ? <p className="py-16 text-center text-sm text-muted">Cargando servidor…</p> : <ServerNotFound />;
  }

  return (
    <>
      <PageHeader
        title={server.name}
        subtitle={template?.name ?? server.template_id}
        actions={
          <>
            <BackLink />
            <ServerActions server={server} />
          </>
        }
      />
      <Tabs idPrefix={TABS_ID} tabs={TABS} selected={tab} onSelect={setTab} ariaLabel="Secciones del servidor" />
      <TabPanel idPrefix={TABS_ID} id={tab}>
        {tab === 'resumen' && <SummaryTab server={server} />}
        {tab === 'consola' && <ConsoleTab server={server} />}
        {tab === 'recursos' && <ResourcesTab server={server} />}
      </TabPanel>
    </>
  );
}
