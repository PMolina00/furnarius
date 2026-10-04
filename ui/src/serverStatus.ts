import type { GameServer } from './types';

export type ServerAction = 'start' | 'stop' | 'restart' | 'delete';
export type StatusTone = 'ok' | 'info' | 'idle' | 'warn' | 'err';
export type StatusFilter = 'all' | 'online' | 'stopped' | 'attention';

export interface ServerStatusView {
  tone: StatusTone;
  label: string;
  busy: boolean;
}

const PENDING_LABELS: Record<ServerAction, string> = {
  start: 'Iniciando…',
  stop: 'Deteniendo…',
  restart: 'Reiniciando…',
  delete: 'Eliminando…',
};

/** Signals Docker uses to stop a container on request (SIGINT, SIGKILL after the stop timeout, SIGTERM). */
const STOP_SIGNAL_EXIT_CODES = new Set([130, 137, 143]);

/** Label for an exited container from its last exit code: 0 or a stop signal is a normal stop, anything else
 *  is shown as an error with the code (never conveyed by colour alone). */
export function exitedStatusView(exitCode: number | null | undefined): ServerStatusView {
  if (exitCode === null || exitCode === undefined || exitCode === 0) {
    return { tone: 'idle', label: 'Detenido', busy: false };
  }
  if (STOP_SIGNAL_EXIT_CODES.has(exitCode)) {
    return { tone: 'idle', label: `Detenido (código ${exitCode})`, busy: false };
  }
  return { tone: 'err', label: `Error (código ${exitCode})`, busy: false };
}

export function resolveServerStatus(
  server: Pick<GameServer, 'docker_status' | 'running'> & Partial<Pick<GameServer, 'exit_code'>>,
  pendingAction?: ServerAction,
): ServerStatusView {
  if (pendingAction) return { tone: 'info', label: PENDING_LABELS[pendingAction], busy: true };
  if (server.running) return { tone: 'ok', label: 'En línea', busy: false };

  switch (server.docker_status) {
    case 'restarting':
      return { tone: 'info', label: 'Reiniciando…', busy: true };
    case 'removing':
      return { tone: 'info', label: 'Eliminando…', busy: true };
    case 'created':
      return { tone: 'idle', label: 'Detenido', busy: false };
    case 'exited':
      return exitedStatusView(server.exit_code);
    case 'paused':
      return { tone: 'idle', label: 'Pausado', busy: false };
    case 'dead':
      return { tone: 'err', label: 'Error', busy: false };
    case undefined:
      // The API omits docker_status when the container is gone or Docker is unreachable.
      return { tone: 'warn', label: 'Sin datos de Docker', busy: false };
    default:
      return { tone: 'warn', label: 'Desconocido', busy: false };
  }
}

export function matchesStatusFilter(status: ServerStatusView, filter: StatusFilter): boolean {
  switch (filter) {
    case 'all':
      return true;
    case 'online':
      return status.tone === 'ok';
    case 'stopped':
      return status.tone === 'idle';
    case 'attention':
      return status.tone === 'err' || status.tone === 'warn';
  }
}

/** Last exit code as text for the detail page; the meaning is spelled out so it is not conveyed by colour. */
export function exitCodeLabel(server: Pick<GameServer, 'running' | 'exit_code'>): string {
  if (server.running) return 'En ejecución';
  const code = server.exit_code;
  if (code === null || code === undefined) return '—';
  if (code === 0) return '0 · salida normal';
  if (STOP_SIGNAL_EXIT_CODES.has(code)) return `${code} · detenido por señal`;
  return `${code} · error`;
}
