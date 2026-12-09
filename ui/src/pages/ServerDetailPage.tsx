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
import { msg } from '../i18n';
import { navigate, ROUTE_PATHS } from '../router';
import { runServerAction } from '../serverActions';
import { exitCodeLabel, resolveServerStatus } from '../serverStatus';
import { isAdmin, isLoadingServers, pendingActions, refreshServers, servers, templatesById } from '../state';
import type { GameServer } from '../types';

type DetailTab = 'resumen' | 'consola' | 'recursos';

function detailTabs(): { id: DetailTab; label: string }[] {
  const m = msg().detail;
  return [
    { id: 'resumen', label: m.tabSummary },
    { id: 'consola', label: m.tabConsole },
    { id: 'recursos', label: m.tabResources },
  ];
}

const TABS_ID = 'server-detail';

function BackLink() {
  return (
    <NavLink
      to={ROUTE_PATHS.servers}
      ariaLabel={msg().detail.back}
      className="grid h-8 w-8 place-items-center rounded-field text-fg-2 transition hover:bg-raised hover:text-fg"
    >
      <Icon name="servers" />
    </NavLink>
  );
}

function ServerNotFound() {
  const m = msg().detail;
  return (
    <EmptyState icon="alert" title={m.notFoundTitle} description={m.notFoundDescription}>
      <NavLink to={ROUTE_PATHS.servers} className="text-[13px] font-semibold text-accent hover:underline">
        {m.back}
      </NavLink>
    </EmptyState>
  );
}

function SummaryTab({ server }: { server: GameServer }) {
  const template = templatesById.value.get(server.template_id);
  const status = resolveServerStatus(server, pendingActions.value[server.uuid]);
  const hostPorts = serverHostPorts(server, template?.ports[0]?.protocol);
  const m = msg().detail;

  return (
    <div className="grid gap-3 p-4 md:px-6 md:py-5 lg:grid-cols-3">
      <InfoCard title={m.cardStatus} icon="info">
        <InfoRow label={m.status}>
          <StatusBadge tone={status.tone} label={status.label} />
        </InfoRow>
        <InfoRow label={m.lastExitCode}>{exitCodeLabel(server)}</InfoRow>
        <InfoRow label={m.execution}>{server.is_emulated ? emulationLabel(server.emulation_layer) : msg().common.native}</InfoRow>
      </InfoCard>
      <InfoCard title={m.cardResources} icon="sliders">
        <InfoRow label={m.ports}>
          {hostPorts.map(({ port, protocol }) => (protocol ? `:${port}/${protocol}` : `:${port}`)).join(' · ')}
        </InfoRow>
        <InfoRow label="RAM">{formatMemory(server.memory_mb)}</InfoRow>
        <InfoRow label="CPU">
          {cpuPriorityLabel(server.cpu_shares)} · {server.cpu_shares}
        </InfoRow>
      </InfoCard>
      <InfoCard title={m.cardInstance} icon="box">
        <InfoRow label={m.template}>{template?.name ?? server.template_id}</InfoRow>
        <InfoRow label="UUID">{server.uuid}</InfoRow>
        <InfoRow label={m.created}>{formatDate(server.created_at)}</InfoRow>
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
          {msg().detail.save}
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
  const m = msg().actions;

  return (
    <>
      {server.running ? (
        <>
          <Button icon="stop" disabled={status.busy} onClick={() => run('stop')}>
            {m.stop}
          </Button>
          <Button icon="restart" disabled={status.busy} onClick={() => run('restart')}>
            {m.restart}
          </Button>
        </>
      ) : (
        <Button variant="primary" icon="play" disabled={status.busy} onClick={() => run('start')}>
          {m.start}
        </Button>
      )}
      {/* Mirrors the server-side DeleteServer permission (admins only); hiding it is UX, the API enforces it. */}
      {isAdmin.value && (
        <Button variant="danger" icon="trash" disabled={status.busy} onClick={() => run('delete')}>
          {m.delete}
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
    return isLoadingServers.value ? <p className="py-16 text-center text-sm text-muted">{msg().detail.loading}</p> : <ServerNotFound />;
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
      <Tabs idPrefix={TABS_ID} tabs={detailTabs()} selected={tab} onSelect={setTab} ariaLabel={msg().detail.sections} />
      <TabPanel idPrefix={TABS_ID} id={tab}>
        {tab === 'resumen' && <SummaryTab server={server} />}
        {tab === 'consola' && <ConsoleTab server={server} />}
        {tab === 'recursos' && <ResourcesTab server={server} />}
      </TabPanel>
    </>
  );
}
