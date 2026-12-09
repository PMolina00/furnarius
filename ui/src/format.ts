import { locale, msg } from './i18n';
import type { GameServer } from './types';

export const CPU_PRIORITY_PRESETS = [512, 1024, 2048] as const;

export function cpuPriorityLabel(shares: number): string {
  const m = msg().format;
  switch (shares) {
    case 512:
      return m.cpuLow;
    case 1024:
      return m.cpuNormal;
    case 2048:
      return m.cpuHigh;
    default:
      return m.cpuCustom;
  }
}

export function formatMemory(megabytes: number): string {
  if (megabytes < 1024) return `${megabytes} MB`;
  const gigabytes = new Intl.NumberFormat(locale.value, { maximumFractionDigits: 1, useGrouping: false });
  return `${gigabytes.format(megabytes / 1024)} GB`;
}

const ARCH_LABELS: Record<string, string> = {
  aarch64: 'ARM64',
  arm64: 'ARM64',
  x86_64: 'x86_64',
  amd64: 'x86_64',
};

export function archLabel(arch: string | undefined): string {
  if (!arch) return '—';
  return ARCH_LABELS[arch.toLowerCase()] ?? arch;
}

export function isArmArch(arch: string | undefined): boolean {
  return archLabel(arch) === 'ARM64';
}

export function roleLabel(role: string): string {
  const m = msg().format;
  if (role === 'admin') return m.roleAdmin;
  if (role === 'editor') return m.roleEditor;
  return role;
}

export function monogram(name: string): string {
  const [first = '', second = ''] = name.match(/[\p{L}\p{N}]+/gu) ?? [];
  if (!first) return '?';
  const letters = second ? first.charAt(0) + second.charAt(0) : first.slice(0, 2);
  return letters.toUpperCase();
}

export function formatDate(isoDate: string): string {
  const date = new Date(isoDate);
  if (Number.isNaN(date.getTime())) return '—';
  return new Intl.DateTimeFormat(locale.value, { day: '2-digit', month: 'short', year: 'numeric' }).format(date);
}

export function errorMessage(error: unknown, fallback: string): string {
  return error instanceof Error && error.message ? error.message : fallback;
}

const EMULATION_LABELS: Record<string, string> = {
  'fex-emu': 'FEX-Emu',
  fex: 'FEX-Emu',
  box64: 'Box64',
};

export function emulationLabel(layer: string | undefined): string {
  if (!layer) return 'FEX-Emu';
  return EMULATION_LABELS[layer.toLowerCase()] ?? layer;
}

/** Host ports to show for a server; servers deployed before mappings were stored fall back to `port` and the template's first protocol. */
export function serverHostPorts(
  server: Pick<GameServer, 'port' | 'ports'>,
  templateProtocol?: string,
): Array<{ port: number; protocol?: string }> {
  if (server.ports.length === 0) return [{ port: server.port, protocol: templateProtocol }];
  return server.ports.map((mapping) => ({ port: mapping.host_port, protocol: mapping.protocol }));
}

/** Hint for the deploy form: how many extra template ports follow the chosen host port. */
export function additionalPortsHint(templatePortCount: number): string | undefined {
  if (templatePortCount <= 1) return undefined;
  return msg().format.extraPorts(templatePortCount - 1);
}
