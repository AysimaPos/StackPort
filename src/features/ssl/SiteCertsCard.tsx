import { Badge } from '../../components/Badge/Badge';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { RENEW_SOON_DAYS } from '../sites/certs';
import { t } from '../../i18n';
import { formatDate } from '../../lib/format';
import type { SiteCert } from '../../types';
import styles from './SslPage.module.css';

interface SiteCertsCardProps {
  certs: SiteCert[];
  saving: boolean;
  onRenew: (siteId: string) => void;
}

export function SiteCertsCard({ certs, saving, onRenew }: SiteCertsCardProps) {
  return (
    <Card title={t('ssl.siteCertsTitle')}>
      {certs.length === 0 ? (
        <p className={styles.hint}>{t('ssl.siteCertsEmpty')}</p>
      ) : (
        <table className={styles.table}>
          <thead>
            <tr>
              <th>{t('sites.domain')}</th>
              <th>{t('ssl.sans')}</th>
              <th>{t('ssl.expires')}</th>
              <th />
            </tr>
          </thead>
          <tbody>
            {certs.map((cert) => (
              <tr key={cert.siteId}>
                <td>{cert.domain}</td>
                <td>{cert.sans.join(', ')}</td>
                <td>
                  {cert.daysLeft < RENEW_SOON_DAYS ? (
                    <span className={styles.expiry}>
                      {formatDate(cert.notAfter)}
                      <Badge tone="warn">{t('ssl.daysLeft', { days: cert.daysLeft })}</Badge>
                    </span>
                  ) : (
                    `${formatDate(cert.notAfter)}, ${t('ssl.daysLeft', { days: cert.daysLeft })}`
                  )}
                </td>
                <td>
                  <Button size="sm" disabled={saving} onClick={() => onRenew(cert.siteId)}>
                    {t('ssl.renew')}
                  </Button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </Card>
  );
}
