import { Button } from '../Button/Button';
import { useToasts } from '../../stores/toasts';
import { t } from '../../i18n';
import styles from './KeyValue.module.css';

export interface KeyValueRow {
  label: string;
  value: string;
  /** Technical values (paths, versions, ids) render in the mono font. */
  mono?: boolean;
  /** Shows a copy button on hover/focus; writes to the clipboard and toasts. */
  copyable?: boolean;
}

interface KeyValueProps {
  rows: KeyValueRow[];
  /** Notified after a successful copy, alongside the app's toast. */
  onCopied?: (value: string) => void;
}

export function KeyValue({ rows, onCopied }: KeyValueProps) {
  const copy = (value: string) => {
    // `navigator.clipboard` can be absent (insecure context, bare jsdom) and can reject;
    // only a fulfilled write earns the "Copied" toast.
    try {
      void Promise.resolve(navigator.clipboard.writeText(value))
        .then(() => {
          useToasts.getState().push({ tone: 'ok', title: t('common.copied') });
          onCopied?.(value);
        })
        .catch(() => undefined);
    } catch {
      /* no clipboard: the value is on screen and can be selected by hand */
    }
  };

  return (
    <dl className={styles.list}>
      {rows.map((row) => (
        <div key={row.label} className={styles.row}>
          <dt className={styles.label}>{row.label}</dt>
          <dd className={[styles.value, row.mono ? styles.mono : null].filter(Boolean).join(' ')}>
            {row.value}
          </dd>
          {row.copyable ? (
            <Button
              variant="ghost"
              size="sm"
              className={styles.copy}
              aria-label={t('common.copy')}
              onClick={() => copy(row.value)}
            >
              {t('common.copy')}
            </Button>
          ) : null}
        </div>
      ))}
    </dl>
  );
}
