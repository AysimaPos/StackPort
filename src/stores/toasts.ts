import { create } from 'zustand';
import { toIpcError, type IpcError } from '../lib/ipc';

export type ToastTone = 'info' | 'ok' | 'warn' | 'danger';
export interface Toast {
  id: number;
  tone: ToastTone;
  title: string;
  body?: string;
  /** Technical cause (AppError.details) — shown verbatim under the hint. */
  details?: string;
}

interface ToastsState {
  toasts: Toast[];
  push: (toast: Omit<Toast, 'id'>) => void;
  dismiss: (id: number) => void;
}

let nextId = 1;

export const useToasts = create<ToastsState>()((set) => ({
  toasts: [],
  push: (toast) => {
    const id = nextId++;
    set((s) => ({ toasts: [...s.toasts, { ...toast, id }] }));
    window.setTimeout(() => set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) })), 6000);
  },
  dismiss: (id) => set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) })),
}));

export function notifyError(e: unknown): void {
  const err = toIpcError(e);
  useToasts.getState().push({ tone: 'danger', title: err.message, body: err.hint, details: err.details });
}

/** Kinds that are not failures: a declined admin prompt, a dismissed keychain dialog, and a TLD
 *  that was already in the list — in every one of them the user ends up where they wanted to be.
 *  `diskFull` and the rest stay danger. */
const WARN_KINDS: ReadonlySet<IpcError['kind']> = new Set(['cancelled', 'adminCancelled', 'duplicateTld']);

/** An expected, user-initiated outcome gets a warn toast with the backend's own message instead
 *  of the danger banner `notifyError` produces for everything else. */
export function reportError(e: unknown): void {
  const err = toIpcError(e);
  if (WARN_KINDS.has(err.kind)) {
    useToasts.getState().push({ tone: 'warn', title: err.message, body: err.hint, details: err.details });
  } else {
    notifyError(err);
  }
}
