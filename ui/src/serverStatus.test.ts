import { describe, expect, it } from 'vitest';
import { matchesStatusFilter, resolveServerStatus } from './serverStatus';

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
