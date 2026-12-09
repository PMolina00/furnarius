import { msg } from './i18n';
import type { GameServer } from './types';

export type ServerAction = 'start' | 'stop' | 'restart' | 'delete';
export type StatusTone = 'ok' | 'info' | 'idle' | 'warn' | 'err';
export type StatusFilter = 'all' | 'online' | 'stopped' | 'attention';

export interface ServerStatusView {
  tone: StatusTone;
  label: string;
  busy: boolean;
}

function pendingLabel(action: ServerAction): string {
  const m = msg().status;
  switch (action) {
    case 'start':
      return m.starting;
    case 'stop':
      return m.stopping;
    case 'restart':
      return m.restarting;
    case 'delete':
      return m.deleting;
  }
}

/** Signals Docker uses to stop a container on request (SIGINT, SIGKILL after the stop timeout, SIGTERM). */
const STOP_SIGNAL_EXIT_CODES = new Set([130, 137, 143]);

/** Label for an exited container from its last exit code: 0 or a stop signal is a normal stop, anything else
 *  is shown as an error with the code (never conveyed by colour alone). */
export function exitedStatusView(exitCode: number | null | undefined): ServerStatusView {
  const m = msg().status;
  if (exitCode === null || exitCode === undefined || exitCode === 0) {
    return { tone: 'idle', label: m.stopped, busy: false };
  }
  if (STOP_SIGNAL_EXIT_CODES.has(exitCode)) {
    return { tone: 'idle', label: m.stoppedWithCode(exitCode), busy: false };
  }
  return { tone: 'err', label: m.errorWithCode(exitCode), busy: false };
}

export function resolveServerStatus(
  server: Pick<GameServer, 'docker_status' | 'running'> & Partial<Pick<GameServer, 'exit_code'>>,
  pendingAction?: ServerAction,
): ServerStatusView {
  if (pendingAction) return { tone: 'info', label: pendingLabel(pendingAction), busy: true };
  const m = msg().status;
  if (server.running) return { tone: 'ok', label: m.online, busy: false };

  switch (server.docker_status) {
    case 'restarting':
      return { tone: 'info', label: m.restarting, busy: true };
    case 'removing':
      return { tone: 'info', label: m.deleting, busy: true };
    case 'created':
      return { tone: 'idle', label: m.stopped, busy: false };
    case 'exited':
      return exitedStatusView(server.exit_code);
    case 'paused':
      return { tone: 'idle', label: m.paused, busy: false };
    case 'dead':
      return { tone: 'err', label: m.error, busy: false };
    case undefined:
      // The API omits docker_status when the container is gone or Docker is unreachable.
      return { tone: 'warn', label: m.noDockerData, busy: false };
    default:
      return { tone: 'warn', label: m.unknown, busy: false };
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
  const m = msg().status;
  if (server.running) return m.running;
  const code = server.exit_code;
  if (code === null || code === undefined) return '—';
  if (code === 0) return m.exitNormal;
  if (STOP_SIGNAL_EXIT_CODES.has(code)) return m.exitSignal(code);
  return m.exitError(code);
}
