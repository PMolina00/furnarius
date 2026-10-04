import type { ComponentChildren } from 'preact';
import { nextTabIndex } from '../tabs';

interface TabsProps<T extends string> {
  /** Prefix for the tab and panel ids, so `aria-controls` and `aria-labelledby` pair up. */
  idPrefix: string;
  tabs: { id: T; label: string }[];
  selected: T;
  onSelect: (id: T) => void;
  ariaLabel: string;
}

const tabId = (idPrefix: string, id: string) => `${idPrefix}-tab-${id}`;
const panelId = (idPrefix: string, id: string) => `${idPrefix}-panel-${id}`;

/** WAI-ARIA tablist with automatic activation and roving tabindex. */
export function Tabs<T extends string>({ idPrefix, tabs, selected, onSelect, ariaLabel }: TabsProps<T>) {
  const handleKeyDown = (event: KeyboardEvent, index: number) => {
    const next = nextTabIndex(index, event.key, tabs.length);
    const target = next === null ? undefined : tabs[next];
    if (!target) return;
    event.preventDefault();
    onSelect(target.id);
    document.getElementById(tabId(idPrefix, target.id))?.focus();
  };

  return (
    <div role="tablist" aria-label={ariaLabel} className="flex gap-1 border-b border-line-soft px-4 md:px-6">
      {tabs.map((tab, index) => {
        const active = tab.id === selected;
        return (
          <button
            key={tab.id}
            id={tabId(idPrefix, tab.id)}
            type="button"
            role="tab"
            aria-selected={active}
            aria-controls={panelId(idPrefix, tab.id)}
            tabIndex={active ? 0 : -1}
            onClick={() => onSelect(tab.id)}
            onKeyDown={(event) => handleKeyDown(event, index)}
            className={`-mb-px h-10 border-b-2 px-3 text-[13px] font-semibold transition ${
              active ? 'border-accent text-fg' : 'border-transparent text-muted hover:text-fg'
            }`}
          >
            {tab.label}
          </button>
        );
      })}
    </div>
  );
}

export function TabPanel({ idPrefix, id, children }: { idPrefix: string; id: string; children: ComponentChildren }) {
  return (
    <div role="tabpanel" id={panelId(idPrefix, id)} aria-labelledby={tabId(idPrefix, id)} tabIndex={0}>
      {children}
    </div>
  );
}
