import { useCallback, useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import { createPortal } from 'react-dom';
import { Button } from '../Button/Button';
import { t } from '../../i18n';
import styles from './Modal.module.css';

interface ModalProps {
  title: string;
  open: boolean;
  onClose: () => void;
  /** The body of the dialog. */
  children: ReactNode;
  /** The button row at the bottom; omitted for a dialog that only reports. */
  actions?: ReactNode;
  /** `false` takes away every exit — Escape, the backdrop and the header button — for a dialog
   *  that must not be left while what it shows is still happening. Default `true`. */
  dismissable?: boolean;
}

const FOCUSABLE =
  'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/**
 * The application's one modal dialog: a scrim, a labelled `role="dialog"`, Escape and a backdrop
 * click to dismiss, and a Tab cycle that cannot leave the dialog — neither by tabbing out of it
 * nor by clicking the scrim first and tabbing from there.
 *
 * Focus moves to the dialog itself (not to its first button) on open, so a screen reader reads
 * the heading before the actions, and returns to whatever opened it on close.
 */
export function Modal({ title, open, onClose, children, actions, dismissable = true }: ModalProps) {
  const titleId = useId();
  const dialog = useRef<HTMLDivElement | null>(null);
  const opener = useRef<HTMLElement | null>(null);
  // A backdrop dismiss must be a click *on* the backdrop, not a text selection that began inside
  // the dialog and happened to end on the scrim — that would discard a half-typed confirmation.
  const [pressedOutside, setPressedOutside] = useState(false);

  // `onClose` identity changes on every parent render; the listener reads it through a ref so the
  // effect below subscribes once per open instead of once per render.
  const close = useRef(onClose);
  close.current = onClose;

  const dismiss = useRef(dismissable);
  dismiss.current = dismissable;

  useEffect(() => {
    if (!open) return undefined;
    const active = document.activeElement;
    // StrictMode runs this twice; the second pass must not capture the dialog it just focused.
    if (active instanceof HTMLElement && active !== dialog.current && !dialog.current?.contains(active))
      opener.current = active;
    dialog.current?.focus();
    const onKey = (e: globalThis.KeyboardEvent) => {
      if (e.key === 'Escape' && dismiss.current) close.current();
    };
    // A click on the scrim lands on a non-focusable element, so the browser drops focus to
    // <body> without firing anything the dialog can see. `onKeyDown` below is bound to the
    // dialog, so from <body> it never runs and the next Tab walks into the page behind the
    // scrim. Whatever focus lands on out there is pulled back in here — for a dismissable
    // dialog too: `aria-modal` means the page behind it is not reachable, whichever way out
    // the header offers. Focus that moved into another dialog stacked above is left alone,
    // or the two traps would fight over it.
    const keepFocus = (e: FocusEvent) => {
      const host = dialog.current;
      if (!host || !(e.target instanceof Node) || host.contains(e.target)) return;
      if (e.target instanceof Element && e.target.closest('[role="dialog"]')) return;
      const first = host.querySelector<HTMLElement>(FOCUSABLE);
      (first ?? host).focus();
    };
    document.addEventListener('keydown', onKey);
    document.addEventListener('focusin', keepFocus);
    return () => {
      document.removeEventListener('keydown', onKey);
      // Removed before the opener is refocused below, or the guard would pull the keyboard back
      // to a dialog that is already gone.
      document.removeEventListener('focusin', keepFocus);
      // By the time this cleanup runs the dialog is gone and focus has fallen to <body>, so the
      // opener gets it back — unless something else has already claimed it.
      const previous = opener.current;
      const active = document.activeElement;
      if (previous?.isConnected && (!active || active === document.body)) previous.focus();
      opener.current = null;
    };
  }, [open]);

  const onKeyDown = useCallback((e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key !== 'Tab') return;
    const host = dialog.current;
    if (!host) return;
    const items = Array.from(host.querySelectorAll<HTMLElement>(FOCUSABLE));
    const first = items[0];
    const last = items[items.length - 1];
    // Nothing focusable inside (a dialog whose only control is disabled): the dialog itself is
    // the fallback, so Tab pressed *inside* cannot hand the keyboard to the page behind the
    // scrim. Focus that has already left — a backdrop click drops it on <body> — never reaches
    // this handler at all; the `focusin` guard in the effect above is what catches that.
    if (!first || !last) {
      e.preventDefault();
      host.focus();
      return;
    }
    if (e.shiftKey && (document.activeElement === first || document.activeElement === host)) {
      e.preventDefault();
      last.focus();
    } else if (!e.shiftKey && document.activeElement === last) {
      e.preventDefault();
      first.focus();
    }
  }, []);

  if (!open) return null;
  // Keep viewport overlays outside card/workspace query containers, including on older WebKit.
  return createPortal(
    <div
      className={styles.backdrop}
      data-testid="modal-backdrop"
      onMouseDown={(e) => setPressedOutside(e.target === e.currentTarget)}
      onClick={(e) => {
        if (dismissable && pressedOutside && e.target === e.currentTarget) onClose();
      }}
    >
      <div
        ref={dialog}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        tabIndex={-1}
        className={styles.dialog}
        onKeyDown={onKeyDown}
      >
        <header className={styles.header}>
          <h2 id={titleId} className={styles.title}>
            {title}
          </h2>
          {dismissable ? (
            <Button variant="ghost" size="sm" onClick={onClose}>
              {t('common.close')}
            </Button>
          ) : null}
        </header>
        <div className={styles.body}>{children}</div>
        {actions ? <footer className={styles.actions}>{actions}</footer> : null}
      </div>
    </div>,
    document.body,
  );
}
