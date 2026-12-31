import { Badge } from '../../components/Badge/Badge';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { t } from '../../i18n';
import type { FirefoxPolicy } from '../../types';
import styles from './SslPage.module.css';

interface FirefoxCardProps {
  firefox: FirefoxPolicy;
  saving: boolean;
  onApply: () => Promise<boolean>;
  onRemove: () => Promise<boolean>;
}

export function FirefoxCard({ firefox, saving, onApply, onRemove }: FirefoxCardProps) {
  return (
    <Card title={t('ssl.firefoxTitle')}>
      {!firefox.installed ? (
        <p className={styles.hint}>{t('ssl.firefoxMissing')}</p>
      ) : (
        <>
          <div className={styles.trustRow}>
            {/* "Applied" is keyed off the CA actually being in Firefox's trust store, not the
                enterprise-policy flag: the two can go out of sync (a partial `apply_policy`, or a
                `remove` that only touches one of them), and caInstalled is the one that determines
                whether HTTPS actually works in Firefox. */}
            <Badge tone={firefox.caInstalled ? 'ok' : 'warn'}>
              {firefox.caInstalled ? t('ssl.firefoxApplied') : t('ssl.firefoxNotApplied')}
            </Badge>
            {firefox.caInstalled ? (
              <Button size="sm" onClick={() => void onRemove()} disabled={saving}>
                {t('ssl.firefoxRemove')}
              </Button>
            ) : (
              <Button
                size="sm"
                variant="primary"
                onClick={() => void onApply()}
                disabled={saving}
                loading={saving}
              >
                {t('ssl.firefoxApply')}
              </Button>
            )}
          </div>
          <p className={styles.hint}>{t('ssl.firefoxHint')}</p>
        </>
      )}
    </Card>
  );
}
