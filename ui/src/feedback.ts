import { signal } from '@preact/signals';

export type ToastKind = 'success' | 'error' | 'info';

export interface Toast {
  id: number;
  kind: ToastKind;
  title: string;
  detail?: string;
}

const TOAST_LIFETIME_MS = 4500;
let nextToastId = 1;

export const toasts = signal<Toast[]>([]);

export function dismissToast(id: number): void {
  toasts.value = toasts.value.filter((toast) => toast.id !== id);
}

export function showToast(kind: ToastKind, title: string, detail?: string): void {
  const id = nextToastId++;
  toasts.value = [...toasts.value, { id, kind, title, detail }];
  setTimeout(() => dismissToast(id), TOAST_LIFETIME_MS);
}

export interface ConfirmationOption {
  label: string;
  warning: string;
}

export interface ConfirmationRequest {
  title: string;
  message: string;
  confirmLabel: string;
  typeToConfirm?: string;
  option?: ConfirmationOption;
}

export interface ConfirmationResult {
  confirmed: boolean;
  optionChecked: boolean;
}

interface PendingConfirmation extends ConfirmationRequest {
  resolve: (result: ConfirmationResult) => void;
}

const CANCELLED: ConfirmationResult = { confirmed: false, optionChecked: false };

export const pendingConfirmation = signal<PendingConfirmation | null>(null);

export function requestConfirmationWithOption(request: ConfirmationRequest): Promise<ConfirmationResult> {
  // Only one dialog can be open: a newer request cancels the previous one.
  pendingConfirmation.value?.resolve(CANCELLED);
  return new Promise((resolve) => {
    pendingConfirmation.value = { ...request, resolve };
  });
}

export async function requestConfirmation(request: ConfirmationRequest): Promise<boolean> {
  return (await requestConfirmationWithOption(request)).confirmed;
}

export function settleConfirmation(confirmed: boolean, optionChecked = false): void {
  pendingConfirmation.value?.resolve({ confirmed, optionChecked: confirmed && optionChecked });
  pendingConfirmation.value = null;
}
