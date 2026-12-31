import { Badge } from '../../components/Badge/Badge';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { EmptyState } from '../../components/EmptyState/EmptyState';
import { t } from '../../i18n';
import { formatDate, formatFingerprint } from '../../lib/format';
import { askUser } from '../../stores/confirm';
import { notifyError, useToasts } from '../../stores/toasts';
import type { SslView } from '../../types';
import styles from './SslPage.module.css';

interface CaCardProps {
  view: SslView;
  saving: boolean;
  onTrust: () => Promise<boolean>;
  onUntrust: () => Promise<boolean>;
  onRegenerate: () => Promise<boolean>;
}

export function CaCard({ view, saving, onTrust, onUntrust, onRegenerate }: CaCardProps) {
  const push = useToasts((s) => s.push);

  // Guarded the same way ConnectionCard copies values: `navigator.clipboard` can be a bare test
  // double, or entirely absent in a locked-down/insecure context, so both the synchronous access
  // and the promise it returns are covered.
  const copy = (value: string) => {
    try {
      Promise.resolve(navigator.clipboard.writeText(value))
        .then(() => push({ tone: 'ok', title: t('mysql.copied') }))
        .catch(notifyError);
    } catch (e) {
      notifyError(e);
    }
  };

  const untrustClick = async () => {
    const agreed = await askUser({
      title: t('ssl.untrustConfirm'),
      body: t('ssl.untrustConfirmBody'),
      action: t('ssl.untrust'),
      danger: true,
    });
    if (agreed) await onUntrust();
  };
  const regenerateClick = async () => {
    const agreed = await askUser({
      title: t('ssl.regenerateConfirm'),
      body: t('ssl.regenerateConfirmBody'),
      action: t('ssl.regenerate'),
      danger: true,
    });
    if (agreed) await onRegenerate();
  };

  if (!view.ca)
    return (
      <Card title={t('ssl.caTitle')}>
        <EmptyState
          title={t('ssl.caMissing')}
          body={t('ssl.caMissingBody')}
          action={
            <Button variant="primary" onClick={() => void onTrust()} disabled={saving} loading={saving}>
              {t('ssl.createAndTrust')}
            </Button>
          }
        />
      </Card>
    );

  const ca = view.ca;
  return (
    <Card title={t('ssl.caTitle')}>
      <dl className={styles.facts}>
        <dt>{t('ssl.subject')}</dt>
        <dd>{ca.subject}</dd>
        <dt>{t('ssl.fingerprint')}</dt>
        <dd className={styles.mono}>{formatFingerprint(ca.fingerprint)}</dd>
        <dt>{t('ssl.expires')}</dt>
        <dd>
          {formatDate(ca.notAfter)}, {t('ssl.daysLeft', { days: ca.daysLeft })}
        </dd>
        <dt>{t('ssl.caPath')}</dt>
        <dd className={styles.copyRow}>
          <span className={styles.path}>{view.caPath}</span>
          <Button
            size="sm"
            variant="ghost"
            aria-label={`${t('mysql.copy')}: ${t('ssl.caPath')}`}
            onClick={() => copy(view.caPath)}
          >
            {t('mysql.copy')}
          </Button>
        </dd>
      </dl>
      <div className={styles.trustRow}>
        <Badge tone={view.trusted ? 'ok' : 'warn'}>
          {view.trusted ? t('ssl.trusted') : t('ssl.notTrusted')}
        </Badge>
        {view.trusted ? (
          <Button size="sm" onClick={() => void untrustClick()} disabled={saving}>
            {t('ssl.untrust')}
          </Button>
        ) : (
          <Button
            size="sm"
            variant="primary"
            onClick={() => void onTrust()}
            disabled={saving}
            loading={saving}
          >
            {t('ssl.trust')}
          </Button>
        )}
      </div>
      {!view.trusted ? <p className={styles.hint}>{t('ssl.trustHint')}</p> : null}
      <div className={styles.actions}>
        <Button variant="danger" onClick={() => void regenerateClick()} disabled={saving}>
          {t('ssl.regenerate')}
        </Button>
      </div>
    </Card>
  );
}
