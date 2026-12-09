import { afterEach, describe, expect, it, vi } from 'vitest';
import { en } from './en';
import { es } from './es';
import { detectLocale } from './index';

/** Dotted paths of every message, with the parameter count of parameterised ones. */
function messageShape(messages: object, prefix = ''): string[] {
  return Object.entries(messages).flatMap(([key, value]) => {
    const path = `${prefix}${key}`;
    if (typeof value === 'function') return [`${path}(${value.length})`];
    if (typeof value === 'object' && value !== null) return messageShape(value, `${path}.`);
    return [path];
  });
}

describe('dictionaries', () => {
  it('have the same keys and parameters in every locale', () => {
    expect(messageShape(es).sort()).toEqual(messageShape(en).sort());
  });

  it('have no empty messages', () => {
    for (const messages of [en, es]) {
      const values = Object.values(messages).flatMap((section) => Object.values(section));
      expect(values.filter((value) => value === '')).toEqual([]);
    }
  });
});

describe('detectLocale', () => {
  it('prefers a saved choice over the browser language', () => {
    expect(detectLocale('es', ['en-US'])).toBe('es');
    expect(detectLocale('en', ['es-AR'])).toBe('en');
  });

  it('uses Spanish for any Spanish browser language', () => {
    expect(detectLocale(null, ['es'])).toBe('es');
    expect(detectLocale(null, ['es-AR', 'en'])).toBe('es');
    expect(detectLocale(null, ['ES-mx'])).toBe('es');
  });

  it('falls back to English for other languages, unknown saved values and no information', () => {
    expect(detectLocale(null, ['fr-FR', 'es'])).toBe('en');
    expect(detectLocale('de', ['de-DE'])).toBe('en');
    expect(detectLocale(null, [])).toBe('en');
  });
});

describe('setLocale', () => {
  afterEach(() => vi.unstubAllGlobals());

  async function freshI18n(stored: Record<string, string>) {
    vi.resetModules();
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => stored[key] ?? null,
      setItem: (key: string, value: string) => {
        stored[key] = value;
      },
    });
    vi.stubGlobal('navigator', { language: 'en-US', languages: ['en-US'] });
    return import('./index');
  }

  it('persists the choice so the next load starts in it', async () => {
    const stored: Record<string, string> = {};
    const first = await freshI18n(stored);
    expect(first.locale.value).toBe('en');

    first.setLocale('es');
    expect(first.locale.value).toBe('es');
    expect(first.msg().nav.servers).toBe('Servidores');

    const reloaded = await freshI18n(stored);
    expect(reloaded.locale.value).toBe('es');
  });

  it('still switches when storage is unavailable', async () => {
    vi.resetModules();
    vi.stubGlobal('localStorage', {
      getItem: () => {
        throw new Error('blocked');
      },
      setItem: () => {
        throw new Error('blocked');
      },
    });
    const i18n = await import('./index');
    i18n.setLocale('es');
    expect(i18n.msg().nav.servers).toBe('Servidores');
  });
});

describe('English output', () => {
  it('formats labels, numbers and dates in English', async () => {
    const { locale } = await import('./index');
    locale.value = 'en';
    const { formatDate, formatMemory } = await import('../format');
    const { resolveServerStatus } = await import('../serverStatus');
    expect(formatMemory(1536)).toBe('1.5 GB');
    expect(formatDate('2026-11-02T18:30:00Z')).toBe('Nov 02, 2026');
    expect(resolveServerStatus({ running: false, docker_status: 'exited', exit_code: 1 }).label).toBe('Error (code 1)');
  });
});
