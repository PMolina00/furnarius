import { describe, expect, it } from 'vitest';
import { MIN_PASSWORD_LENGTH, passwordError } from './validation';

describe('passwordError', () => {
  it('rejects passwords shorter than the minimum', () => {
    expect(passwordError('abc')).toBe(`Mínimo ${MIN_PASSWORD_LENGTH} caracteres.`);
  });

  it('accepts passwords at the minimum length', () => {
    expect(passwordError('abcd')).toBeNull();
  });
});
