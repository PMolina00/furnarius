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

export function resolveServerStatus(
  server: Pick<GameServer, 'docker_status' | 'running'>,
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
    case 'exited':
      return { tone: 'idle', label: 'Detenido', busy: false };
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
