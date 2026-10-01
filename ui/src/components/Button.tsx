import type { ComponentChildren } from 'preact';
import { Icon, type IconName } from './Icon';

type ButtonVariant = 'primary' | 'secondary' | 'ghost' | 'danger' | 'danger-solid';
type ButtonSize = 'sm' | 'md' | 'lg';

const VARIANT_CLASSES: Record<ButtonVariant, string> = {
  primary: 'border-accent bg-accent text-accent-ink hover:brightness-110',
  secondary: 'border-line bg-raised text-fg hover:bg-line/70',
  ghost: 'border-transparent bg-transparent text-fg-2 hover:bg-raised hover:text-fg',
  danger: 'border-err/30 bg-err/10 text-err hover:bg-err/20',
  'danger-solid': 'border-err bg-err text-[#1A0606] hover:brightness-110',
};

const SIZE_CLASSES: Record<ButtonSize, string> = {
  sm: 'h-8 px-3 text-[13px]',
  md: 'h-9 px-3.5 text-[13px]',
  lg: 'h-10 px-4 text-sm',
};

interface ButtonProps {
  variant?: ButtonVariant;
  size?: ButtonSize;
  icon?: IconName;
  busy?: boolean;
  disabled?: boolean;
  type?: 'button' | 'submit';
  form?: string;
  title?: string;
  ariaLabel?: string;
  className?: string;
  onClick?: () => void;
  children?: ComponentChildren;
}

export function Spinner({ className = 'h-3.5 w-3.5' }: { className?: string }) {
  return (
    <span
      className={`inline-block flex-none animate-spin rounded-full border-2 border-current border-r-transparent ${className}`}
      aria-hidden="true"
    />
  );
}

export function Button({
  variant = 'secondary',
  size = 'sm',
  icon,
  busy = false,
  disabled = false,
  type = 'button',
  form,
  title,
  ariaLabel,
  className = '',
  onClick,
  children,
}: ButtonProps) {
  return (
    <button
      type={type}
      form={form}
      title={title}
      aria-label={ariaLabel}
      disabled={disabled || busy}
      onClick={onClick}
      className={`inline-flex items-center justify-center gap-1.5 whitespace-nowrap rounded-field border font-semibold transition disabled:cursor-not-allowed disabled:opacity-40 ${VARIANT_CLASSES[variant]} ${SIZE_CLASSES[size]} ${className}`}
    >
      {busy ? <Spinner /> : icon && <Icon name={icon} />}
      {children}
    </button>
  );
}

interface IconButtonProps extends Omit<ButtonProps, 'children' | 'icon' | 'ariaLabel' | 'title'> {
  icon: IconName;
  label: string;
}

export function IconButton({ icon, label, variant = 'ghost', className = '', ...rest }: IconButtonProps) {
  return (
    <Button
      {...rest}
      variant={variant}
      icon={icon}
      title={label}
      ariaLabel={label}
      className={`w-8 px-0 ${className}`}
    />
  );
}
