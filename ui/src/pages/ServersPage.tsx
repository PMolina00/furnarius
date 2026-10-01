import type { ComponentChildren } from 'preact';
import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { Button } from '../components/Button';
import { EmptyState } from '../components/EmptyState';
import { INPUT_CLASSES } from '../components/Field';
import { Icon } from '../components/Icon';
import { PageHeader } from '../components/PageHeader';
import { type ServerRowData, ServerTable } from '../components/ServerTable';
import { archLabel, formatMemory } from '../format';
import { matchesStatusFilter, resolveServerStatus, type StatusFilter } from '../serverStatus';
import {
  healthInfo,
  isLoadingServers,
  openDeployModal,
  pendingActions,
  servers,
  systemInfo,
  templates,
  templatesById,
} from '../state';

const STATUS_FILTERS: { value: StatusFilter; label: string }[] = [
  { value: 'all', label: 'Todos' },
  { value: 'online', label: 'En línea' },
  { value: 'stopped', label: 'Detenidos' },
  { value: 'attention', label: 'Con problemas' },
];

const ALL_TEMPLATES = 'all';

function StatCard({ label, children, footer }: { label: string; children: ComponentChildren; footer?: ComponentChildren }) {
  return (
    <div className="flex flex-col gap-1.5 rounded-card border border-line-soft bg-surface px-3.5 py-3">
      <span className="font-mono text-[10.5px] font-semibold uppercase tracking-[0.08em] text-muted">{label}</span>
      <div className="text-[22px] font-bold leading-tight text-fg">{children}</div>
      {footer && <div className="text-[11.5px] text-muted">{footer}</div>}
    </div>
  );
}

function FilterChip({ label, count, active, onClick }: { label: string; count: number; active: boolean; onClick: () => void }) {
  return (
    <button
      type="button"
      aria-pressed={active}
      onClick={onClick}
      className={`inline-flex h-8 items-center gap-1.5 rounded-full border px-3 text-[12.5px] font-medium transition ${
        active ? 'border-line bg-raised text-fg' : 'border-line-soft text-fg-2/80 hover:text-fg'
      }`}
    >
      {label}
      <span className="font-mono text-[10.5px] text-muted">{count}</span>
    </button>
  );
}

function useSlashShortcut(targetRef: { current: HTMLInputElement | null }): void {
  useEffect(() => {
    const focusOnSlash = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      const typing = target?.closest('input, textarea, select, [contenteditable="true"]');
      if (event.key !== '/' || typing) return;
      event.preventDefault();
      targetRef.current?.focus();
    };
    window.addEventListener('keydown', focusOnSlash);
    return () => window.removeEventListener('keydown', focusOnSlash);
  }, [targetRef]);
}

export function ServersPage() {
  const serverList = servers.value;
  const pending = pendingActions.value;
  const templateMap = templatesById.value;
  const health = healthInfo.value;
  const hostArch = systemInfo.value?.host_arch;

  const [query, setQuery] = useState('');
  const [statusFilter, setStatusFilter] = useState<StatusFilter>('all');
  const [templateFilter, setTemplateFilter] = useState(ALL_TEMPLATES);
  const searchRef = useRef<HTMLInputElement>(null);
  useSlashShortcut(searchRef);

  const rows = useMemo<ServerRowData[]>(
    () =>
      serverList.map((server) => ({
        server,
        status: resolveServerStatus(server, pending[server.uuid]),
        template: templateMap.get(server.template_id),
      })),
    [serverList, pending, templateMap],
  );

  const normalizedQuery = query.trim().toLowerCase();
  const searchedRows = rows.filter(
    (row) =>
      (templateFilter === ALL_TEMPLATES || row.server.template_id === templateFilter) &&
      (!normalizedQuery || row.server.name.toLowerCase().includes(normalizedQuery)),
  );
  const visibleRows = searchedRows.filter((row) => matchesStatusFilter(row.status, statusFilter));

  const onlineCount = rows.filter((row) => row.status.tone === 'ok').length;
  const emulatedCount = serverList.filter((server) => server.is_emulated).length;
  const assignedMemory = serverList.reduce((total, server) => total + server.memory_mb, 0);
  const onlineRatio = serverList.length > 0 ? (onlineCount / serverList.length) * 100 : 0;
  const dockerConnected = health?.docker.connected ?? false;

  const headerActions = (
    <>
      <label className="relative hidden sm:block">
        <span className="sr-only">Buscar servidor</span>
        <Icon name="search" className="pointer-events-none absolute left-2.5 top-1/2 h-4 w-4 -translate-y-1/2 text-muted" />
        <input
          ref={searchRef}
          type="search"
          value={query}
          onInput={(event) => setQuery(event.currentTarget.value)}
          placeholder="Buscar servidor…"
          className={`${INPUT_CLASSES} h-8 w-56 pl-8 pr-8 text-[12.5px]`}
        />
        <kbd className="pointer-events-none absolute right-2 top-1/2 -translate-y-1/2 rounded border border-line px-1.5 font-mono text-[10.5px] text-muted">
          /
        </kbd>
      </label>
      <Button variant="primary" icon="plus" onClick={() => openDeployModal()}>
        Nuevo servidor
      </Button>
    </>
  );

  return (
    <>
      <PageHeader
        title="Servidores"
        subtitle={`${serverList.length} ${serverList.length === 1 ? 'instancia' : 'instancias'} · ${onlineCount} en línea`}
        actions={headerActions}
      />

      <div className="flex flex-col gap-4 p-4 md:px-6 md:py-5">
        <section aria-label="Resumen del host" className="grid grid-cols-2 gap-3 lg:grid-cols-4">
          <StatCard
            label="En línea"
            footer={
              <div className="mt-1 h-1.5 overflow-hidden rounded-full bg-line">
                <div className="h-full rounded-full bg-ok" style={{ width: `${onlineRatio}%` }} />
              </div>
            }
          >
            <span className="font-mono">
              {onlineCount}
              <span className="text-sm font-medium text-muted"> / {serverList.length}</span>
            </span>
          </StatCard>
          <StatCard label="RAM asignada" footer={`en ${serverList.length} contenedores`}>
            <span className="font-mono">{formatMemory(assignedMemory)}</span>
          </StatCard>
          <StatCard
            label="Arquitectura"
            footer={emulatedCount > 0 ? `${emulatedCount} con emulación x86` : 'Todo en ejecución nativa'}
          >
            <span className="font-mono">{archLabel(hostArch)}</span>
          </StatCard>
          <StatCard label="Motor Docker" footer={dockerConnected ? `Docker ${health?.docker.version ?? ''}` : health?.docker.error}>
            <span className={dockerConnected ? 'text-ok' : 'text-warn'}>{dockerConnected ? 'Conectado' : 'Degradado'}</span>
          </StatCard>
        </section>

        {serverList.length === 0 ? (
          isLoadingServers.value ? (
            <p className="py-16 text-center text-sm text-muted">Cargando servidores…</p>
          ) : (
            <div className="rounded-card border border-line-soft bg-sunken">
              <EmptyState
                icon="box"
                title="Todavía no hay servidores"
                description="Elige una plantilla preconfigurada y despliega el primero."
              >
                <Button variant="primary" size="md" icon="plus" onClick={() => openDeployModal()}>
                  Desplegar servidor
                </Button>
                <div className="flex flex-wrap justify-center gap-2">
                  {templates.value.map((template) => (
                    <button
                      key={template.id}
                      type="button"
                      onClick={() => openDeployModal(template.id)}
                      className="rounded-field border border-line px-2.5 py-1 font-mono text-[11px] text-fg-2 transition hover:border-accent hover:text-fg"
                    >
                      {template.name}
                    </button>
                  ))}
                </div>
              </EmptyState>
            </div>
          )
        ) : (
          <>
            <div className="flex flex-wrap items-center gap-2">
              {STATUS_FILTERS.map((filter) => (
                <FilterChip
                  key={filter.value}
                  label={filter.label}
                  count={searchedRows.filter((row) => matchesStatusFilter(row.status, filter.value)).length}
                  active={statusFilter === filter.value}
                  onClick={() => setStatusFilter(filter.value)}
                />
              ))}
              <div className="flex-1" />
              <label className="flex items-center gap-2 text-xs text-muted">
                Juego
                <select
                  value={templateFilter}
                  onChange={(event) => setTemplateFilter(event.currentTarget.value)}
                  className={`${INPUT_CLASSES} h-8 w-auto py-0 text-[12.5px]`}
                >
                  <option value={ALL_TEMPLATES}>Todos</option>
                  {templates.value.map((template) => (
                    <option key={template.id} value={template.id}>
                      {template.name}
                    </option>
                  ))}
                </select>
              </label>
            </div>

            {visibleRows.length > 0 ? (
              <ServerTable rows={visibleRows} />
            ) : (
              <p className="rounded-card border border-line-soft bg-sunken py-10 text-center text-sm text-muted">
                Ningún servidor coincide con los filtros.
              </p>
            )}
          </>
        )}
      </div>
    </>
  );
}
