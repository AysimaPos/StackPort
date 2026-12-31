import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { t } from '../../i18n';
import { formatDate } from '../../lib/format';
import { ipc } from '../../lib/ipc';
import { reportError } from '../../stores/toasts';
import type { CertInfo } from '../../types';
import styles from './SslPage.module.css';

/** `localhost` is always a SAN of the built-in certificate and the default server always exists,
 *  so this URL has a page behind it even before a single site (or phpMyAdmin) is installed.
 *  443 is implicit in a plain https:// URL; any other port has to be spelled out. */
const httpsTestUrl = (httpsPort: number): string =>
  httpsPort === 443 ? 'https://localhost' : `https://localhost:${httpsPort}`;

interface DefaultCertCardProps {
  cert: CertInfo | null;
  httpsPort: number;
  httpsActive: boolean;
}

export function DefaultCertCard({ cert, httpsPort, httpsActive }: DefaultCertCardProps) {
  const url = httpsTestUrl(httpsPort);
  return (
    <Card title={t('ssl.defaultTitle')} description={t('ssl.defaultHint')}>
      <dl className={styles.facts}>
        <dt>{t('ssl.sans')}</dt>
        <dd>{cert ? cert.sans.join(', ') : '—'}</dd>
        <dt>{t('ssl.expires')}</dt>
        <dd>{cert ? `${formatDate(cert.notAfter)}, ${t('ssl.daysLeft', { days: cert.daysLeft })}` : '—'}</dd>
        <dt>{t('ssl.httpsPort')}</dt>
        <dd>{httpsPort}</dd>
      </dl>
      {!httpsActive ? <p className={styles.hint}>{t('ssl.httpsInactive')}</p> : null}
      <div className={styles.actions}>
        <Button
          disabled={!httpsActive}
          onClick={() => void ipc.systemOpenUrl(url).catch(reportError)}
        >
          {t('ssl.openTest', { url })}
        </Button>
      </div>
    </Card>
  );
}
