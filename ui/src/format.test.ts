import { describe, expect, it } from 'vitest';
import {
  archLabel,
  cpuPriorityLabel,
  emulationLabel,
  errorMessage,
  formatDate,
  formatMemory,
  isArmArch,
  monogram,
  roleLabel,
} from './format';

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
