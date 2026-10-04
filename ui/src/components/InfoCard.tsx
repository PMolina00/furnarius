import type { ComponentChildren } from 'preact';
import { Icon, type IconName } from './Icon';

export function InfoCard({ title, icon, children }: { title: string; icon: IconName; children: ComponentChildren }) {
  return (
    <section className="rounded-card border border-line-soft bg-surface p-4">
      <h2 className="mb-2 flex items-center gap-2 text-sm font-bold text-fg">
        <Icon name={icon} className="h-4 w-4 text-accent" />
        {title}
      </h2>
      <dl>{children}</dl>
    </section>
  );
}

export function InfoRow({ label, children }: { label: string; children: ComponentChildren }) {
  return (
    <div className="flex items-center justify-between gap-4 border-t border-line-soft py-2 text-[13px]">
      <dt className="text-muted">{label}</dt>
      <dd className="min-w-0 truncate text-right font-mono text-[12px] text-fg-2">{children}</dd>
    </div>
  );
}
