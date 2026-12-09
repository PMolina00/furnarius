import type { ComponentChildren } from 'preact';
import { useEffect } from 'preact/hooks';
import { msg } from '../i18n';
import { IconButton } from './Button';

type ModalWidth = 'sm' | 'md' | 'lg' | 'xl';

const WIDTH_CLASSES: Record<ModalWidth, string> = {
  sm: 'max-w-sm',
  md: 'max-w-md',
  lg: 'max-w-lg',
  xl: 'max-w-5xl',
};

interface ModalProps {
  title: string;
  description?: ComponentChildren;
  headerExtra?: ComponentChildren;
  footer?: ComponentChildren;
  width?: ModalWidth;
  bare?: boolean;
  onClose: () => void;
  children: ComponentChildren;
}

export function Modal({ title, description, headerExtra, footer, width = 'md', bare = false, onClose, children }: ModalProps) {
  useEffect(() => {
    const closeOnEscape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', closeOnEscape);
    return () => window.removeEventListener('keydown', closeOnEscape);
  }, [onClose]);

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-3 backdrop-blur-sm sm:p-6" onClick={onClose}>
      <div
        role="dialog"
        aria-modal="true"
        aria-label={title}
        onClick={(event) => event.stopPropagation()}
        className={`flex max-h-[92vh] w-full flex-col overflow-hidden rounded-dialog border border-line bg-surface shadow-2xl shadow-black/50 ${WIDTH_CLASSES[width]}`}
      >
        <div className="flex items-center gap-3 border-b border-line-soft px-5 py-3.5">
          <div className="min-w-0 flex-1">
            <h2 className="truncate text-[15px] font-bold text-fg">{title}</h2>
            {description && <p className="mt-0.5 truncate text-xs text-muted">{description}</p>}
          </div>
          {headerExtra}
          <IconButton icon="x" label={msg().dialogs.close} onClick={onClose} />
        </div>
        <div className={bare ? 'flex min-h-0 flex-1 flex-col' : 'flex-1 overflow-y-auto px-5 py-4'}>{children}</div>
        {footer && <div className="flex justify-end gap-2 border-t border-line-soft px-5 py-3">{footer}</div>}
      </div>
    </div>
  );
}
