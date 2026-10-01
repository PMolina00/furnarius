import { monogram } from '../format';

export function Monogram({ name, large = false }: { name: string; large?: boolean }) {
  return (
    <span
      aria-hidden="true"
      className={`grid flex-none place-items-center rounded-lg border border-line bg-raised font-mono font-bold text-fg-2 ${
        large ? 'h-11 w-11 text-sm' : 'h-9 w-9 text-xs'
      }`}
    >
      {monogram(name)}
    </span>
  );
}
