import type { ComponentChildren } from 'preact';
import type { StatusTone } from '../serverStatus';

const STATUS_CLASSES: Record<StatusTone, { badge: string; dot: string }> = {
  ok: { badge: 'bg-ok/10 text-ok', dot: 'h-[7px] w-[7px] rounded-full bg-ok animate-status-pulse' },
  info: {
    badge: 'bg-info/10 text-info',
    dot: 'h-[9px] w-[9px] rounded-full border-2 border-info border-r-transparent animate-spin',
  },
  idle: { badge: 'bg-idle/15 text-idle', dot: 'h-[7px] w-[7px] rounded-full border-[1.5px] border-idle' },
  warn: { badge: 'bg-warn/10 text-warn', dot: 'h-[7px] w-[7px] rounded-[2px] bg-warn' },
  err: { badge: 'bg-err/10 text-err', dot: 'h-[7px] w-[7px] rotate-45 rounded-[1px] bg-err' },
};

export function StatusBadge({ tone, label }: { tone: StatusTone; label: string }) {
  const classes = STATUS_CLASSES[tone];
  return (
    <span
      className={`inline-flex h-[22px] items-center gap-1.5 whitespace-nowrap rounded-full px-2.5 text-xs font-semibold ${classes.badge}`}
    >
      <span className={`flex-none ${classes.dot}`} aria-hidden="true" />
      {label}
    </span>
  );
}

type TagTone = 'neutral' | 'warn' | 'accent' | 'info';

const TAG_CLASSES: Record<TagTone, string> = {
  neutral: 'border-line text-fg-2',
  warn: 'border-warn/35 text-warn',
  accent: 'border-accent/35 bg-accent/10 text-[#FF9A68]',
  info: 'border-info/30 bg-info/10 text-info',
};

export function Tag({ tone = 'neutral', children }: { tone?: TagTone; children: ComponentChildren }) {
  return (
    <span
      className={`inline-flex h-5 items-center whitespace-nowrap rounded border px-1.5 font-mono text-[10.5px] font-semibold ${TAG_CLASSES[tone]}`}
    >
      {children}
    </span>
  );
}
