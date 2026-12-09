import { beforeEach, describe, expect, it } from 'vitest';
import { passwordError } from './validation';
import { locale } from './i18n';

// The expected strings below are the Spanish ones; the English locale is covered in i18n.test.ts.
beforeEach(() => {
  locale.value = 'es';
});

describe('passwordError', () => {
  it('rejects passwords shorter than the minimum', () => {
    expect(passwordError('a'.repeat(11))).toBe('Mínimo 12 caracteres.');
    expect(passwordError('abc')).toBe('Mínimo 12 caracteres.');
  });

  it('accepts passwords at the minimum and maximum length', () => {
    expect(passwordError('a'.repeat(12))).toBeNull();
    expect(passwordError('a'.repeat(128))).toBeNull();
  });

  it('rejects passwords longer than the maximum', () => {
    expect(passwordError('a'.repeat(129))).toBe('Máximo 128 caracteres.');
  });

  it('counts Unicode code points like the server, not UTF-16 units', () => {
    // Each emoji is one code point but two UTF-16 units.
    expect(passwordError('😀'.repeat(12))).toBeNull();
    expect(passwordError('😀'.repeat(11))).toBe('Mínimo 12 caracteres.');
    expect(passwordError('😀'.repeat(128))).toBeNull();
  });
});
