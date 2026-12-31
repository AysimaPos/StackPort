import { cloneElement, isValidElement, useId, type ReactElement, type ReactNode } from 'react';
import styles from './Field.module.css';

interface FieldProps {
  label: string;
  hint?: string;
  error?: string;
  htmlFor?: string;
  /** `row` is a settings line; `wide` gives the control more room; `stack` puts the label on top,
   *  for a field that shares its line with a button. */
  layout?: 'row' | 'wide' | 'stack';
  children: ReactNode;
}

/** What `cloneElement` is allowed to add: both are valid on every control this wraps. */
interface Described {
  'aria-invalid'?: boolean;
  'aria-describedby'?: string;
}

export function Field({ label, hint, error, htmlFor, layout = 'row', children }: FieldProps) {
  const errorId = useId();
  // `role="alert"` announces the message when it appears; a screen-reader user who tabs back into
  // the field afterwards hears nothing about it, so the control itself has to carry the state and
  // point at the text. The child is cloned rather than made a render prop so no call site changes.
  const control =
    error && isValidElement(children)
      ? cloneElement(children as ReactElement<Described>, {
          'aria-invalid': true,
          'aria-describedby': errorId,
        })
      : children;
  return (
    <div className={layout === 'row' ? styles.field : `${styles.field} ${styles[layout]}`}>
      <label className={styles.label} htmlFor={htmlFor}>
        {label}
      </label>
      {control}
      {error ? (
        <p id={errorId} className={styles.error} role="alert">
          {error}
        </p>
      ) : hint ? (
        <p className={styles.hint}>{hint}</p>
      ) : null}
    </div>
  );
}
