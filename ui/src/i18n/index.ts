import { signal } from '@preact/signals';
import { en, type Messages } from './en';
import { es } from './es';

export type Locale = 'en' | 'es';

export const LOCALES: readonly Locale[] = ['en', 'es'];

/** Each language is named in itself, so the switcher stays usable whatever the active locale. */
export const LOCALE_NAMES: Record<Locale, string> = { en: 'English', es: 'Español' };

const DICTIONARIES: Record<Locale, Messages> = { en, es };

const STORAGE_KEY = 'furnarius_locale';

function isLocale(value: unknown): value is Locale {
  return value === 'en' || value === 'es';
}

/** A saved choice wins; otherwise the browser's preferred language picks Spanish for `es*` and English for anything else. */
export function detectLocale(saved: string | null, browserLanguages: readonly string[]): Locale {
  if (isLocale(saved)) return saved;
  return (browserLanguages[0] ?? '').toLowerCase().startsWith('es') ? 'es' : 'en';
}

function savedLocale(): string | null {
  try {
    return localStorage.getItem(STORAGE_KEY);
  } catch {
    // Storage can be disabled (privacy settings) or absent (tests): fall back to the browser language.
    return null;
  }
}

function browserLanguages(): readonly string[] {
  if (typeof navigator === 'undefined') return [];
  return navigator.languages?.length ? navigator.languages : [navigator.language];
}

function applyDocumentLanguage(value: Locale): void {
  if (typeof document !== 'undefined') document.documentElement.lang = value;
}

export const locale = signal<Locale>(detectLocale(savedLocale(), browserLanguages()));
applyDocumentLanguage(locale.value);

export function setLocale(next: Locale): void {
  locale.value = next;
  applyDocumentLanguage(next);
  try {
    localStorage.setItem(STORAGE_KEY, next);
  } catch {
    // Without storage the choice only lasts until the page is reloaded.
  }
}

/** Messages of the active locale. Reading it while rendering subscribes the component, so it re-renders on a switch. */
export function msg(): Messages {
  return DICTIONARIES[locale.value];
}

/** Messages of every locale, for code that must recognise text produced in either language. */
export function allMessages(): readonly Messages[] {
  return LOCALES.map((code) => DICTIONARIES[code]);
}
