import type { ComponentChildren } from 'preact';
import { useEffect, useMemo, useRef, useState } from 'preact/hooks';
import { Button } from '../components/Button';
import { EmptyState } from '../components/EmptyState';
import { INPUT_CLASSES } from '../components/Field';
import { Icon } from '../components/Icon';
import { PageHeader } from '../components/PageHeader';
import { type ServerRowData, ServerTable } from '../components/ServerTable';
import { archLabel, formatMemory } from '../format';
import { locale, msg } from '../i18n';
import { matchesStatusFilter, resolveServerStatus, type StatusFilter } from '../serverStatus';
import {
  isLoadingServers,
  openDeployModal,
  pendingActions,
  servers,
  systemInfo,
  templates,
  templatesById,
} from '../state';

function statusFilters(): { value: StatusFilter; label: string }[] {
  const m = msg().servers;
  return [
    { value: 'all', label: m.filterAll },
    { value: 'online', label: m.filterOnline },
    { value: 'stopped', label: m.filterStopped },
    { value: 'attention', label: m.filterAttention },
  ];
}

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
  const hostArch = systemInfo.value?.host_arch;
  const docker = systemInfo.value?.docker;

  const [query, setQuery] = useState('');
  const [statusFilter, setStatusFilter] = useState<StatusFilter>('all');
  const [templateFilter, setTemplateFilter] = useState(ALL_TEMPLATES);
  const searchRef = useRef<HTMLInputElement | null>(null);
  useSlashShortcut(searchRef);

  const activeLocale = locale.value;
  // The status labels are translated text, so the rows are rebuilt when the language changes.
  const rows = useMemo<ServerRowData[]>(
    () =>
      serverList.map((server) => ({
        server,
        status: resolveServerStatus(server, pending[server.uuid]),
        template: templateMap.get(server.template_id),
      })),
    [serverList, pending, templateMap, activeLocale],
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
  const dockerConnected = docker?.connected ?? false;
  const m = msg().servers;

  const headerActions = (
    <>
      <label className="relative hidden sm:block">
        <span className="sr-only">{m.search}</span>
        <Icon name="search" className="pointer-events-none absolute left-2.5 top-1/2 h-4 w-4 -translate-y-1/2 text-muted" />
        <input
          ref={searchRef}
          type="search"
          value={query}
          onInput={(event) => setQuery(event.currentTarget.value)}
          placeholder={m.searchPlaceholder}
          className={`${INPUT_CLASSES} h-8 w-56 pl-8 pr-8 text-[12.5px]`}
        />
        <kbd className="pointer-events-none absolute right-2 top-1/2 -translate-y-1/2 rounded border border-line px-1.5 font-mono text-[10.5px] text-muted">
          /
        </kbd>
      </label>
      <Button variant="primary" icon="plus" onClick={() => openDeployModal()}>
        {m.newServer}
      </Button>
    </>
  );

  return (
    <>
      <PageHeader
        title={m.title}
        subtitle={m.subtitle(serverList.length, onlineCount)}
        actions={headerActions}
      />

      <div className="flex flex-col gap-4 p-4 md:px-6 md:py-5">
        <section aria-label={m.hostSummary} className="grid grid-cols-2 gap-3 lg:grid-cols-4">
          <StatCard
            label={m.statOnline}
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
          <StatCard label={m.statMemory} footer={m.statMemoryFooter(serverList.length)}>
            <span className="font-mono">{formatMemory(assignedMemory)}</span>
          </StatCard>
          <StatCard
            label={m.statArch}
            footer={emulatedCount > 0 ? m.statEmulated(emulatedCount) : m.statAllNative}
          >
            <span className="font-mono">{archLabel(hostArch)}</span>
          </StatCard>
          <StatCard label={m.statDocker} footer={dockerConnected ? `Docker ${docker?.version ?? ''}` : docker?.error}>
            <span className={dockerConnected ? 'text-ok' : 'text-warn'}>{dockerConnected ? m.dockerConnected : m.dockerDegraded}</span>
          </StatCard>
        </section>

        {serverList.length === 0 ? (
          isLoadingServers.value ? (
            <p className="py-16 text-center text-sm text-muted">{m.loading}</p>
          ) : (
            <div className="rounded-card border border-line-soft bg-sunken">
              <EmptyState
                icon="box"
                title={m.emptyTitle}
                description={m.emptyDescription}
              >
                <Button variant="primary" size="md" icon="plus" onClick={() => openDeployModal()}>
                  {m.deploy}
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
              {statusFilters().map((filter) => (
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
                {m.gameFilter}
                <select
                  value={templateFilter}
                  onChange={(event) => setTemplateFilter(event.currentTarget.value)}
                  className={`${INPUT_CLASSES} h-8 w-auto py-0 text-[12.5px]`}
                >
                  <option value={ALL_TEMPLATES}>{m.allGames}</option>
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
                {m.noMatches}
              </p>
            )}
          </>
        )}
      </div>
    </>
  );
}
