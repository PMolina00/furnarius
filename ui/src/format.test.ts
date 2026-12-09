import { beforeEach, describe, expect, it } from 'vitest';
import {
  additionalPortsHint,
  archLabel,
  cpuPriorityLabel,
  emulationLabel,
  errorMessage,
  formatDate,
  formatMemory,
  isArmArch,
  monogram,
  roleLabel,
  serverHostPorts,
} from './format';
import { locale } from './i18n';

// The expected strings below are the Spanish ones; the English locale is covered in i18n.test.ts.
beforeEach(() => {
  locale.value = 'es';
});

describe('formatMemory', () => {
  it('keeps megabytes below one gigabyte', () => {
    expect(formatMemory(512)).toBe('512 MB');
  });

  it('shows whole gigabytes without decimals', () => {
    expect(formatMemory(4096)).toBe('4 GB');
  });

  it('uses a decimal comma for fractional gigabytes', () => {
    expect(formatMemory(2560)).toBe('2,5 GB');
  });
});

describe('cpuPriorityLabel', () => {
  it('names the three presets', () => {
    expect(cpuPriorityLabel(512)).toBe('Baja');
    expect(cpuPriorityLabel(1024)).toBe('Normal');
    expect(cpuPriorityLabel(2048)).toBe('Alta');
  });

  it('falls back for custom values', () => {
    expect(cpuPriorityLabel(768)).toBe('Personalizada');
  });
});

describe('archLabel', () => {
  it('normalizes ARM aliases', () => {
    expect(archLabel('aarch64')).toBe('ARM64');
    expect(archLabel('arm64')).toBe('ARM64');
    expect(isArmArch('aarch64')).toBe(true);
    expect(isArmArch('x86_64')).toBe(false);
  });

  it('handles missing values', () => {
    expect(archLabel(undefined)).toBe('—');
  });
});

describe('monogram', () => {
  it('uses the initials of the first two words', () => {
    expect(monogram('Minecraft (PaperMC)')).toBe('MP');
    expect(monogram('Valheim Dedicated Server')).toBe('VD');
  });

  it('uses the first two letters of a single word', () => {
    expect(monogram('valheim')).toBe('VA');
  });

  it('never returns an empty string', () => {
    expect(monogram('***')).toBe('?');
  });
});

describe('misc helpers', () => {
  it('translates roles', () => {
    expect(roleLabel('admin')).toBe('Administrador');
    expect(roleLabel('editor')).toBe('Editor');
  });

  it('rejects invalid dates', () => {
    expect(formatDate('not-a-date')).toBe('—');
  });

  it('extracts error messages with a fallback', () => {
    expect(errorMessage(new Error('boom'), 'fallback')).toBe('boom');
    expect(errorMessage('boom', 'fallback')).toBe('fallback');
  });
});

describe('emulationLabel', () => {
  it('names known emulation layers', () => {
    expect(emulationLabel('fex-emu')).toBe('FEX-Emu');
    expect(emulationLabel('box64')).toBe('Box64');
  });

  it('defaults to FEX-Emu and keeps unknown names', () => {
    expect(emulationLabel(undefined)).toBe('FEX-Emu');
    expect(emulationLabel('qemu')).toBe('qemu');
  });
});

describe('serverHostPorts', () => {
  it('uses the stored mappings and ignores the template protocol', () => {
    const server = {
      port: 2466,
      ports: [
        { host_port: 2466, container_port: 2456, protocol: 'udp' as const },
        { host_port: 2467, container_port: 2457, protocol: 'udp' as const },
      ],
    };
    expect(serverHostPorts(server, 'tcp')).toEqual([
      { port: 2466, protocol: 'udp' },
      { port: 2467, protocol: 'udp' },
    ]);
  });

  it('falls back to the primary port and template protocol for servers without mappings', () => {
    expect(serverHostPorts({ port: 25565, ports: [] }, 'tcp')).toEqual([{ port: 25565, protocol: 'tcp' }]);
  });

  it('leaves the protocol undefined when the template is unknown', () => {
    expect(serverHostPorts({ port: 25565, ports: [] })).toEqual([{ port: 25565, protocol: undefined }]);
  });
});

describe('additionalPortsHint', () => {
  it('has no hint for templates with at most one port', () => {
    expect(additionalPortsHint(0)).toBeUndefined();
    expect(additionalPortsHint(1)).toBeUndefined();
  });

  it('uses the singular for one extra port', () => {
    expect(additionalPortsHint(2)).toBe('+1 puerto adicional con el mismo desplazamiento');
  });

  it('uses the plural for several extra ports', () => {
    expect(additionalPortsHint(4)).toBe('+3 puertos adicionales con el mismo desplazamiento');
  });
});
