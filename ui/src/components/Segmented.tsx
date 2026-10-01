export interface SegmentedOption<T extends string | number> {
  value: T;
  label: string;
  hint?: string;
}

interface SegmentedProps<T extends string | number> {
  options: SegmentedOption<T>[];
  value: T;
  onChange: (value: T) => void;
  ariaLabel: string;
}

export function Segmented<T extends string | number>({ options, value, onChange, ariaLabel }: SegmentedProps<T>) {
  return (
    <div role="radiogroup" aria-label={ariaLabel} className="flex gap-1 rounded-lg border border-line bg-surface p-[3px]">
      {options.map((option) => {
        const selected = option.value === value;
        return (
          <button
            key={option.value}
            type="button"
            role="radio"
            aria-checked={selected}
            onClick={() => onChange(option.value)}
            className={`flex h-8 flex-1 items-center justify-center gap-1.5 rounded-field text-[12.5px] font-semibold transition ${
              selected ? 'bg-raised text-fg shadow-[inset_0_0_0_1px_rgb(var(--line))]' : 'text-muted hover:text-fg-2'
            }`}
          >
            {option.label}
            {option.hint && <span className="font-mono text-[10.5px] font-medium text-muted">{option.hint}</span>}
          </button>
        );
      })}
    </div>
  );
}
