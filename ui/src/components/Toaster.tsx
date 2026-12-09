import { dismissToast, toasts, type ToastKind } from '../feedback';
import { msg } from '../i18n';
import { IconButton } from './Button';
import { Icon, type IconName } from './Icon';

const KIND_STYLES: Record<ToastKind, { icon: IconName; classes: string }> = {
  success: { icon: 'check', classes: 'bg-ok/15 text-ok' },
  error: { icon: 'alert', classes: 'bg-err/15 text-err' },
  info: { icon: 'info', classes: 'bg-info/15 text-info' },
};

export function Toaster() {
  return (
    <div
      aria-live="polite"
      className="pointer-events-none fixed bottom-20 right-4 z-[60] flex w-[min(360px,calc(100vw-2rem))] flex-col gap-2 md:bottom-5 md:right-5"
    >
      {toasts.value.map((toast) => {
        const style = KIND_STYLES[toast.kind];
        return (
          <div
            key={toast.id}
            role={toast.kind === 'error' ? 'alert' : 'status'}
            className="pointer-events-auto flex animate-toast-in items-start gap-3 rounded-card border border-line bg-raised py-2.5 pl-3 pr-1.5 shadow-xl shadow-black/40"
          >
            <span className={`mt-0.5 grid h-6 w-6 flex-none place-items-center rounded-full ${style.classes}`}>
              <Icon name={style.icon} className="h-3.5 w-3.5" />
            </span>
            <div className="min-w-0 flex-1 pt-0.5">
              <p className="text-[13px] font-semibold text-fg">{toast.title}</p>
              {toast.detail && <p className="mt-0.5 break-words text-xs text-muted">{toast.detail}</p>}
            </div>
            <IconButton icon="x" label={msg().dialogs.dismiss} onClick={() => dismissToast(toast.id)} />
          </div>
        );
      })}
    </div>
  );
}
