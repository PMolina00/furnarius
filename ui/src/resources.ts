import { CPU_PRIORITY_PRESETS, cpuPriorityLabel } from './format';
import { msg } from './i18n';
import type { SegmentedOption } from './components/Segmented';
import type { GameServer, GameTemplate, UpdateResourcesPayload } from './types';

/** Message when the memory limit is under the template's minimum; `undefined` when it is acceptable. */
export function memoryError(memoryMb: number, template: GameTemplate | undefined): string | undefined {
  if (template && memoryMb < template.resources.min_memory_mb) {
    return msg().format.templateMinMemory(template.resources.min_memory_mb);
  }
  return undefined;
}

/** CPU priority choices: the presets plus the template default and the current value when they are custom. */
export function cpuOptions(template: GameTemplate | undefined, current?: number): SegmentedOption<number>[] {
  const values: number[] = [...CPU_PRIORITY_PRESETS];
  for (const extra of [template?.resources.cpu_shares, current]) {
    if (extra !== undefined && !values.includes(extra)) values.push(extra);
  }
  return values.map((shares) => ({ value: shares, label: cpuPriorityLabel(shares), hint: String(shares) }));
}

/** Only the fields that differ from the stored server, or `null` when nothing changed. */
export function changedResources(server: GameServer, memoryMb: number, cpuShares: number): UpdateResourcesPayload | null {
  const payload: UpdateResourcesPayload = {};
  if (memoryMb !== server.memory_mb) payload.memory_mb = memoryMb;
  if (cpuShares !== server.cpu_shares) payload.cpu_shares = cpuShares;
  return Object.keys(payload).length > 0 ? payload : null;
}

/** Lowering the limit under a running game may kill it if it already uses more memory. */
export function lowersMemoryWhileRunning(server: GameServer, memoryMb: number): boolean {
  return server.running && memoryMb < server.memory_mb;
}
