import styles from './ValidationOutput.module.css';

interface ValidationOutputProps {
  title: string;
  /** Skipped entirely when empty (e.g. an informational `nginx -t` echo has no separate message). */
  message?: string;
  hint?: string;
  /** Raw validator output (`AppError.details`), shown verbatim in monospace. */
  details?: string;
  tone?: 'danger' | 'info';
}

export function ValidationOutput({ title, message, hint, details, tone = 'danger' }: ValidationOutputProps) {
  return (
    <div role={tone === 'danger' ? 'alert' : 'status'} className={`${styles.box} ${styles[tone]}`}>
      <p className={styles.title}>{title}</p>
      {message ? <p className={styles.message}>{message}</p> : null}
      {hint ? <p className={styles.hint}>{hint}</p> : null}
      {details ? <pre className={styles.details}>{details}</pre> : null}
    </div>
  );
}
