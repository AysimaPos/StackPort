import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { t } from '../../i18n';
import { ipc } from '../../lib/ipc';
import { notifyError, useToasts } from '../../stores/toasts';
import type { MysqlConnection } from '../../types';
import styles from './MysqlPage.module.css';

interface ConnectionCardProps {
  connection: MysqlConnection;
  phpmyadminUrl: string | null;
}

export function ConnectionCard({ connection, phpmyadminUrl }: ConnectionCardProps) {
  const push = useToasts((s) => s.push);
  // `navigator.clipboard.writeText` is a real Promise in the webview, but a test double may be a
  // bare `vi.fn()` that returns `undefined` — wrapping keeps both cases safe to `.then` off of.
  // `navigator.clipboard` itself can also be entirely absent (an insecure context, a locked-down
  // embedder, an older jsdom in a test); accessing `.writeText` on it would then throw
  // synchronously, outside the promise chain, so the whole call is wrapped in a try/catch too.
  const copy = (value: string) => {
    try {
      Promise.resolve(navigator.clipboard.writeText(value))
        .then(() => push({ tone: 'ok', title: t('mysql.copied') }))
        .catch(notifyError);
    } catch (e) {
      notifyError(e);
    }
  };
  const row = (label: string, value: string, copyValue?: string) => (
    <>
      <dt>{label}</dt>
      <dd className={styles.copyRow}>
        <span>{value}</span>
        {copyValue !== undefined ? (
          <Button
            size="sm"
            variant="ghost"
            aria-label={`${t('mysql.copy')}: ${label}`}
            onClick={() => copy(copyValue)}
          >
            {t('mysql.copy')}
          </Button>
        ) : null}
      </dd>
    </>
  );
  return (
    <Card title={t('mysql.connectionTitle')}>
      <dl className={styles.facts}>
        {row(t('mysql.host'), connection.host, connection.host)}
        {row(t('mysql.port'), String(connection.port), String(connection.port))}
        {row(t('mysql.user'), connection.user, connection.user)}
        {/* This row shows only whether a password is set, so there is nothing meaningful to put
            on its own clipboard button — but the password is not actually withheld from the
            frontend: the `.env` snippet in the `<pre>` below does carry it in plain text. The
            configuration itself no longer does — `settings_get` and every `SettingsView.config`
            redact `mysql.rootPassword` to `""`. Acceptable for a single-user local tool. */}
        {row(t('mysql.password'), connection.passwordSet ? t('mysql.passwordSet') : t('mysql.passwordEmpty'))}
        {row(t('mysql.socket'), connection.socket, connection.socket)}
      </dl>
      <div className={styles.envRow}>
        <span className={styles.hint}>{t('mysql.envSnippet')}</span>
        <Button
          size="sm"
          variant="ghost"
          aria-label={`${t('mysql.copy')}: ${t('mysql.envSnippet')}`}
          onClick={() => copy(connection.envSnippet)}
        >
          {t('mysql.copy')}
        </Button>
      </div>
      <pre className={styles.pre}>{connection.envSnippet}</pre>
      <div className={styles.actions}>
        <Button
          disabled={!phpmyadminUrl}
          onClick={() => {
            if (phpmyadminUrl) void ipc.systemOpenUrl(phpmyadminUrl).catch(notifyError);
          }}
        >
          {t('mysql.openPhpMyAdmin')}
        </Button>
      </div>
    </Card>
  );
}
