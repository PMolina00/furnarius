import type { ComponentChildren } from 'preact';
import { Icon, type IconName } from './Icon';

interface EmptyStateProps {
  icon: IconName;
  title: string;
  description: ComponentChildren;
  children?: ComponentChildren;
}

export function EmptyState({ icon, title, description, children }: EmptyStateProps) {
  return (
    <div className="flex flex-col items-center gap-3 px-6 py-16 text-center">
      <span className="grid h-16 w-16 place-items-center rounded-full border border-dashed border-line text-accent">
        <Icon name={icon} className="h-7 w-7" />
      </span>
      <h2 className="text-base font-bold text-fg">{title}</h2>
      <p className="max-w-sm text-[13px] leading-relaxed text-muted">{description}</p>
      {children && <div className="mt-1 flex flex-col items-center gap-3">{children}</div>}
    </div>
  );
}
