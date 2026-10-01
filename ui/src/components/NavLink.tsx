import type { ComponentChildren } from 'preact';
import { navigate } from '../router';

interface NavLinkProps {
  to: string;
  active?: boolean;
  className?: string;
  ariaLabel?: string;
  children: ComponentChildren;
}

export function NavLink({ to, active = false, className = '', ariaLabel, children }: NavLinkProps) {
  const handleClick = (event: MouseEvent) => {
    // Let the browser handle new-tab and modified clicks natively.
    if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    navigate(to);
  };

  return (
    <a href={to} onClick={handleClick} aria-current={active ? 'page' : undefined} aria-label={ariaLabel} className={className}>
      {children}
    </a>
  );
}
