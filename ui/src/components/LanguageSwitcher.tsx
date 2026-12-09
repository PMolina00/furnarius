import { locale, LOCALE_NAMES, LOCALES, msg, setLocale, type Locale } from '../i18n';
import { INPUT_CLASSES } from './Field';

export function LanguageSwitcher({ className = '' }: { className?: string }) {
  return (
    <label className={`flex items-center gap-2 text-xs text-muted ${className}`}>
      <span>{msg().common.language}</span>
      <select
        value={locale.value}
        onChange={(event) => setLocale(event.currentTarget.value as Locale)}
        className={`${INPUT_CLASSES} h-8 w-auto py-0 text-[12.5px]`}
      >
        {LOCALES.map((code) => (
          <option key={code} value={code} lang={code}>
            {LOCALE_NAMES[code]}
          </option>
        ))}
      </select>
    </label>
  );
}
