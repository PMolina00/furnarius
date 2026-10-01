import type { ComponentChildren } from 'preact';

interface PageHeaderProps {
  title: string;
  subtitle?: ComponentChildren;
  actions?: ComponentChildren;
}

export function PageHeader({ title, subtitle, actions }: PageHeaderProps) {
  return (
    <header className="flex min-h-14 flex-wrap items-center gap-3 border-b border-line-soft px-4 py-3 md:px-6">
      <div className="mr-auto min-w-0">
        <h1 className="text-lg font-bold tracking-tight text-fg">{title}</h1>
        {subtitle && <p className="text-xs text-muted">{subtitle}</p>}
      </div>
      {actions && <div className="flex flex-wrap items-center gap-2">{actions}</div>}
    </header>
  );
}
