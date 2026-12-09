import { cpuPriorityLabel, emulationLabel, formatMemory, serverHostPorts } from '../format';
import { msg } from '../i18n';
import { serverDetailPath } from '../router';
import { runServerAction } from '../serverActions';
import type { ServerStatusView } from '../serverStatus';
import { consoleActiveServer, isAdmin, resourcesActiveServer } from '../state';
import type { GameServer, GameTemplate } from '../types';
import { StatusBadge, Tag } from './Badges';
import { IconButton } from './Button';
import { Monogram } from './Monogram';
import { NavLink } from './NavLink';

export interface ServerRowData {
  server: GameServer;
  status: ServerStatusView;
  template?: GameTemplate;
}

const GRID_COLUMNS =
  'grid grid-cols-[minmax(0,1fr)_auto] items-center gap-3 md:grid-cols-[minmax(0,2fr)_minmax(0,1.1fr)_minmax(0,.8fr)_minmax(0,.8fr)_minmax(0,.9fr)_auto]';

function RowActions({ server, status }: Pick<ServerRowData, 'server' | 'status'>) {
  const disabled = status.busy;
  const m = msg().actions;
  return (
    <div className="flex w-[164px] items-center justify-end gap-0.5">
      {server.running ? (
        <>
          <IconButton icon="stop" label={m.stop} disabled={disabled} onClick={() => runServerAction(server, 'stop')} />
          <IconButton icon="restart" label={m.restart} disabled={disabled} onClick={() => runServerAction(server, 'restart')} />
        </>
      ) : (
        <IconButton
          icon="play"
          label={m.start}
          disabled={disabled}
          className="text-ok hover:text-ok"
          onClick={() => runServerAction(server, 'start')}
        />
      )}
      <IconButton icon="terminal" label={m.openConsole} onClick={() => (consoleActiveServer.value = server)} />
      <IconButton icon="sliders" label={m.editResources} onClick={() => (resourcesActiveServer.value = server)} />
      {/* Mirrors the server-side DeleteServer permission (admins only); hiding it is UX, the API enforces it. */}
      {isAdmin.value && (
        <IconButton
          icon="trash"
          label={m.delete}
          disabled={disabled}
          className="hover:text-err"
          onClick={() => runServerAction(server, 'delete')}
        />
      )}
    </div>
  );
}

function ServerRow({ server, status, template }: ServerRowData) {
  const hostPorts = serverHostPorts(server, template?.ports[0]?.protocol);
  return (
    <div className={`${GRID_COLUMNS} min-h-[60px] border-t border-line-soft px-3.5 py-2.5 transition hover:bg-surface`}>
      <div className="flex min-w-0 items-center gap-3">
        <Monogram name={template?.name ?? server.template_id} />
        <div className="min-w-0 leading-snug">
          <NavLink
            to={serverDetailPath(server.uuid)}
            className="block truncate rounded-sm text-[13.5px] font-semibold text-fg hover:text-accent hover:underline focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent"
          >
            {server.name}
          </NavLink>
          <div className="flex min-w-0 items-center gap-1.5 text-[11.5px] text-muted">
            <span className="truncate">{template?.name ?? server.template_id}</span>
            {server.is_emulated ? <Tag tone="warn">{emulationLabel(server.emulation_layer)}</Tag> : <Tag>{msg().common.native}</Tag>}
          </div>
          <div className="mt-1 md:hidden">
            <StatusBadge tone={status.tone} label={status.label} />
          </div>
        </div>
      </div>
      <div className="hidden md:block">
        <StatusBadge tone={status.tone} label={status.label} />
      </div>
      <div className="hidden md:block">
        {hostPorts.map(({ port, protocol }) => (
          <p key={`${port}/${protocol ?? ''}`} className="font-mono text-[13px] text-fg">
            :{port}
            {protocol && <span className="text-muted">/{protocol}</span>}
          </p>
        ))}
      </div>
      <p className="hidden font-mono text-[13px] text-fg md:block">{formatMemory(server.memory_mb)}</p>
      <p className="hidden text-[13px] text-fg-2 md:block">
        {cpuPriorityLabel(server.cpu_shares)} <span className="font-mono text-[11px] text-muted">{server.cpu_shares}</span>
      </p>
      <RowActions server={server} status={status} />
    </div>
  );
}

export function ServerTable({ rows }: { rows: ServerRowData[] }) {
  return (
    <div className="overflow-hidden rounded-card border border-line-soft bg-sunken">
      <div
        className={`${GRID_COLUMNS} h-9 px-3.5 font-mono text-[10.5px] font-semibold uppercase tracking-[0.08em] text-muted`}
        aria-hidden="true"
      >
        <span>{msg().servers.columnServer}</span>
        <span className="hidden md:block">{msg().servers.columnStatus}</span>
        <span className="hidden md:block">{msg().servers.columnPort}</span>
        <span className="hidden md:block">RAM</span>
        <span className="hidden md:block">CPU</span>
        <span className="w-[164px]" />
      </div>
      {rows.map((row) => (
        <ServerRow key={row.server.uuid} {...row} />
      ))}
    </div>
  );
}
