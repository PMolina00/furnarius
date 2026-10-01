import type { ComponentChildren } from 'preact';

export const INPUT_CLASSES =
  'h-9 w-full rounded-field border border-line bg-surface px-3 text-[13.5px] text-fg placeholder:text-muted transition focus:border-accent focus:outline-none focus:ring-[3px] focus:ring-accent/20';

export const INPUT_ERROR_CLASSES = 'border-err focus:border-err focus:ring-err/20';

interface FieldProps {
  label: ComponentChildren;
  htmlFor: string;
  hint?: ComponentChildren;
  error?: string | null;
  children: ComponentChildren;
}

export function Field({ label, htmlFor, hint, error, children }: FieldProps) {
  return (
    <div className="flex flex-col gap-1.5">
      <label htmlFor={htmlFor} className="text-xs font-semibold text-fg-2">
        {label}
      </label>
      {children}
      {error ? (
        <p className="text-[11.5px] text-err" role="alert">
          {error}
        </p>
      ) : (
        hint && <p className="text-[11.5px] text-muted">{hint}</p>
      )}
    </div>
  );
}

export function inputClasses(hasError: boolean): string {
  return hasError ? `${INPUT_CLASSES} ${INPUT_ERROR_CLASSES}` : INPUT_CLASSES;
}
