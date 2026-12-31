import { useToasts, type ToastTone } from '../../stores/toasts';
import { t } from '../../i18n';
import { Icon, type IconName } from '../Icon/Icon';
import styles from './ToastHost.module.css';

const signs: Record<ToastTone, IconName> = { info: 'info', ok: 'check', warn: 'alert', danger: 'alert' };

export function ToastHost() {
  const toasts = useToasts((s) => s.toasts);
  const dismiss = useToasts((s) => s.dismiss);
  if (toasts.length === 0) return null;
  return (
    <div className={styles.host} aria-live="polite">
      {toasts.map((toast) => (
        <div key={toast.id} className={`${styles.toast} ${styles[toast.tone]}`} role="status">
          <span className={styles.sign}>
            <Icon name={signs[toast.tone]} size={16} />
          </span>
          <div className={styles.text}>
            <p className={styles.title}>{toast.title}</p>
            {toast.body ? (
              <p className={styles.body}>
                {t('error.hint')}: {toast.body}
              </p>
            ) : null}
            {toast.details ? <p className={styles.details}>{toast.details}</p> : null}
          </div>
          <button
            type="button"
            className={styles.close}
            onClick={() => dismiss(toast.id)}
            aria-label={t('common.close')}
          >
            <Icon name="x" size={14} />
          </button>
        </div>
      ))}
    </div>
  );
}
