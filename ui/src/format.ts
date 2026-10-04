import type { GameServer } from './types';

export const CPU_PRIORITY_PRESETS = [512, 1024, 2048] as const;

const CPU_PRIORITY_LABELS: Record<number, string> = {
  512: 'Baja',
  1024: 'Normal',
  2048: 'Alta',
};

export function cpuPriorityLabel(shares: number): string {
  return CPU_PRIORITY_LABELS[shares] ?? 'Personalizada';
}

export function formatMemory(megabytes: number): string {
  if (megabytes < 1024) return `${megabytes} MB`;
  const gigabytes = megabytes / 1024;
  const value = Number.isInteger(gigabytes) ? String(gigabytes) : gigabytes.toFixed(1).replace('.', ',');
  return `${value} GB`;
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

const ROLE_LABELS: Record<string, string> = {
  admin: 'Administrador',
  editor: 'Editor',
};

export function roleLabel(role: string): string {
  return ROLE_LABELS[role] ?? role;
}

export function monogram(name: string): string {
  const [first = '', second = ''] = name.match(/[\p{L}\p{N}]+/gu) ?? [];
  if (!first) return '?';
  const letters = second ? first.charAt(0) + second.charAt(0) : first.slice(0, 2);
  return letters.toUpperCase();
}

const DATE_FORMATTER = new Intl.DateTimeFormat('es', {
  day: '2-digit',
  month: 'short',
  year: 'numeric',
});

export function formatDate(isoDate: string): string {
  const date = new Date(isoDate);
  return Number.isNaN(date.getTime()) ? '—' : DATE_FORMATTER.format(date);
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
  const extra = templatePortCount - 1;
  return extra === 1
    ? '+1 puerto adicional con el mismo desplazamiento'
    : `+${extra} puertos adicionales con el mismo desplazamiento`;
}
