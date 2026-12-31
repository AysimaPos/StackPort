import { Badge } from '../../components/Badge/Badge';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { t } from '../../i18n';
import { formatBytes } from '../../lib/format';
import { ipc } from '../../lib/ipc';
import { reportError } from '../../stores/toasts';
import type { SystemInfo } from '../../types';
import styles from './SummaryCards.module.css';

export function SystemCard({ system, php }: { system: SystemInfo | null; php: string[] }) {
  const root = system?.rootPath;
  return (
    <Card title={t('dashboard.system')}>
      {system ? (
        <dl className={styles.facts}>
          <dt>{t('dashboard.osVersion')}</dt>
          <dd>{system.osVersion}</dd>
          <dt>{t('dashboard.arch')}</dt>
          <dd>{system.arch}</dd>
          <dt>{t('dashboard.diskFree')}</dt>
          <dd>{formatBytes(system.diskFreeBytes)}</dd>
          <dt>{t('dashboard.installedPhp')}</dt>
          <dd>{php.length > 0 ? php.join(', ') : t('dashboard.noPhp')}</dd>
          <dt>{t('dashboard.clt')}</dt>
          <dd>
            {system.cltInstalled ? (
              t('dashboard.cltOk')
            ) : (
              <Badge tone="warn">{t('dashboard.cltMissing')}</Badge>
            )}
          </dd>
          <dt>{t('dashboard.root')}</dt>
          <dd className={styles.root}>
            <span className={styles.path}>{root ?? '—'}</span>
            {root ? (
              <Button size="sm" onClick={() => void ipc.systemReveal(root).catch(reportError)}>
                {t('dashboard.reveal')}
              </Button>
            ) : null}
          </dd>
        </dl>
      ) : (
        <p className={styles.muted}>{t('common.loading')}</p>
      )}
    </Card>
  );
}
