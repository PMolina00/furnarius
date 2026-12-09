import { beforeEach, describe, expect, it } from 'vitest';
import { exitCodeLabel, exitedStatusView, matchesStatusFilter, resolveServerStatus } from './serverStatus';
import { locale } from './i18n';

// The expected strings below are the Spanish ones; the English locale is covered in i18n.test.ts.
beforeEach(() => {
  locale.value = 'es';
});

describe('resolveServerStatus', () => {
  it('reports running containers as online', () => {
    expect(resolveServerStatus({ running: true, docker_status: 'running' })).toEqual({
      tone: 'ok',
      label: 'En línea',
      busy: false,
    });
  });

  it('lets a pending action override the Docker state', () => {
    const status = resolveServerStatus({ running: false, docker_status: 'exited' }, 'start');
    expect(status).toEqual({ tone: 'info', label: 'Iniciando…', busy: true });
  });

  it('treats created and exited containers as stopped', () => {
    expect(resolveServerStatus({ running: false, docker_status: 'created' }).tone).toBe('idle');
    expect(resolveServerStatus({ running: false, docker_status: 'exited' }).tone).toBe('idle');
  });

  it('flags dead containers as errors', () => {
    expect(resolveServerStatus({ running: false, docker_status: 'dead' }).label).toBe('Error');
  });

  it('warns when Docker did not report a state', () => {
    expect(resolveServerStatus({ running: false }).tone).toBe('warn');
  });

  it('marks restarting containers as busy', () => {
    expect(resolveServerStatus({ running: false, docker_status: 'restarting' }).busy).toBe(true);
  });
});

describe('exitedStatusView', () => {
  it('shows a normal stop when there is no exit code or it is zero', () => {
    const stopped = { tone: 'idle', label: 'Detenido', busy: false };
    expect(exitedStatusView(null)).toEqual(stopped);
    expect(exitedStatusView(undefined)).toEqual(stopped);
    expect(exitedStatusView(0)).toEqual(stopped);
  });

  it('shows the signals Docker uses to stop a container as a stop with the code', () => {
    expect(exitedStatusView(143)).toEqual({ tone: 'idle', label: 'Detenido (código 143)', busy: false });
  });

  it('shows any other code as an error with the code', () => {
    expect(exitedStatusView(1)).toEqual({ tone: 'err', label: 'Error (código 1)', busy: false });
  });

  it('is used for exited containers when the server carries an exit code', () => {
    expect(resolveServerStatus({ running: false, docker_status: 'exited', exit_code: 2 })).toEqual({
      tone: 'err',
      label: 'Error (código 2)',
      busy: false,
    });
    expect(resolveServerStatus({ running: false, docker_status: 'exited' }).label).toBe('Detenido');
  });
});

describe('matchesStatusFilter', () => {
  const online = resolveServerStatus({ running: true, docker_status: 'running' });
  const stopped = resolveServerStatus({ running: false, docker_status: 'exited' });
  const broken = resolveServerStatus({ running: false, docker_status: 'dead' });

  it('keeps everything with the "all" filter', () => {
    expect([online, stopped, broken].every((s) => matchesStatusFilter(s, 'all'))).toBe(true);
  });

  it('splits online, stopped and attention groups', () => {
    expect(matchesStatusFilter(online, 'online')).toBe(true);
    expect(matchesStatusFilter(stopped, 'online')).toBe(false);
    expect(matchesStatusFilter(stopped, 'stopped')).toBe(true);
    expect(matchesStatusFilter(broken, 'attention')).toBe(true);
    expect(matchesStatusFilter(online, 'attention')).toBe(false);
  });
});

describe('exitCodeLabel', () => {
  it('shows running, unknown and clean exits', () => {
    expect(exitCodeLabel({ running: true, exit_code: null })).toBe('En ejecución');
    expect(exitCodeLabel({ running: false, exit_code: null })).toBe('—');
    expect(exitCodeLabel({ running: false, exit_code: 0 })).toBe('0 · salida normal');
  });

  it('tells a stop signal from an error', () => {
    expect(exitCodeLabel({ running: false, exit_code: 137 })).toBe('137 · detenido por señal');
    expect(exitCodeLabel({ running: false, exit_code: 1 })).toBe('1 · error');
  });
});
