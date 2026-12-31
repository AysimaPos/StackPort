import type { ReactNode } from 'react';
import styles from './Table.module.css';

interface TableProps {
  className?: string;
  caption?: ReactNode;
  /** The page owns the data shape: pass its own <thead>/<tbody>. */
  children: ReactNode;
}

/** Shared table look only — header, row and cell styling live in the module CSS. */
export function Table({ className, caption, children }: TableProps) {
  const classes = [styles.table, className].filter(Boolean).join(' ');
  return (
    <table className={classes}>
      {caption ? <caption className={styles.caption}>{caption}</caption> : null}
      {children}
    </table>
  );
}
