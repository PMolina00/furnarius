import { beforeEach, describe, expect, it } from 'vitest';
import { changedResources, cpuOptions, lowersMemoryWhileRunning, memoryError } from './resources';
import type { GameServer, GameTemplate } from './types';
import { locale } from './i18n';

// The expected strings below are the Spanish ones; the English locale is covered in i18n.test.ts.
beforeEach(() => {
  locale.value = 'es';
});

function server(overrides: Partial<GameServer> = {}): GameServer {
  return {
    id: 1,
    uuid: 'u-1',
    name: 'Test',
    template_id: 'valheim',
    status: 'running',
    exit_code: null,
    port: 2456,
    ports: [],
    memory_mb: 4096,
    cpu_shares: 1024,
    environment: {},
    created_at: 't',
    updated_at: 't',
    running: true,
    is_emulated: false,
    ...overrides,
  };
}

function template(minMemoryMb: number, cpuShares: number): GameTemplate {
  return {
    id: 'valheim',
    name: 'Valheim',
    description: '',
    images: {},
    ports: [],
    environment: {},
    resources: { min_memory_mb: minMemoryMb, default_memory_mb: 4096, cpu_shares: cpuShares },
  } as unknown as GameTemplate;
}

describe('changedResources', () => {
  it('returns null when nothing changed', () => {
    expect(changedResources(server(), 4096, 1024)).toBeNull();
  });

  it('sends only the fields that changed', () => {
    expect(changedResources(server(), 8192, 1024)).toEqual({ memory_mb: 8192 });
    expect(changedResources(server(), 4096, 512)).toEqual({ cpu_shares: 512 });
    expect(changedResources(server(), 8192, 512)).toEqual({ memory_mb: 8192, cpu_shares: 512 });
  });
});

describe('memoryError and cpuOptions', () => {
  it('reports a memory limit below the template minimum', () => {
    expect(memoryError(1023, template(1024, 1024))).toBe('La plantilla exige al menos 1024 MB.');
    expect(memoryError(1024, template(1024, 1024))).toBeUndefined();
    expect(memoryError(1, undefined)).toBeUndefined();
  });

  it('lists the template default and the current value once each', () => {
    const values = (shares: number | undefined, current: number | undefined) =>
      cpuOptions(shares === undefined ? undefined : template(1024, shares), current).map((option) => option.value);

    expect(values(undefined, undefined)).toEqual([512, 1024, 2048]);
    expect(values(1500, 1500)).toEqual([512, 1024, 2048, 1500]);
    expect(values(1500, 700)).toEqual([512, 1024, 2048, 1500, 700]);
    expect(values(1024, 2048)).toEqual([512, 1024, 2048]);
  });
});

describe('lowersMemoryWhileRunning', () => {
  it('is true only for a running server and a lower limit', () => {
    expect(lowersMemoryWhileRunning(server(), 2048)).toBe(true);
    expect(lowersMemoryWhileRunning(server(), 4096)).toBe(false);
    expect(lowersMemoryWhileRunning(server(), 8192)).toBe(false);
    expect(lowersMemoryWhileRunning(server({ running: false }), 2048)).toBe(false);
  });
});
