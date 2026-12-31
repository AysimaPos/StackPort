import { Badge } from '../../components/Badge/Badge';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { Icon } from '../../components/Icon/Icon';
import { TextLink } from '../../components/TextLink/TextLink';
import { ValidationOutput } from '../../components/ValidationOutput/ValidationOutput';
import { t } from '../../i18n';
import { ipc, type IpcError } from '../../lib/ipc';
import { reportError } from '../../stores/toasts';
import type { SitesView } from '../../types';
import { siteKindLabel } from '../sites/siteKindLabel';
import styles from './SummaryCards.module.css';

interface SitesSummaryCardProps {
  view: SitesView | null;
  /** The last load failed; a list from an earlier load stays visible under the message. */
  error: IpcError | null;
  /** Whether Nginx answers, which is what decides if an address opens. */
  answering: boolean;
}

export function SitesSummaryCard({ view, error, answering }: SitesSummaryCardProps) {
  return (
    <Card
      title={t('dashboard.sites')}
      actions={<TextLink to="/sites">{t('dashboard.goSites')}</TextLink>}
    >
      {error ? (
        <ValidationOutput title={t('common.loadFailed')} message={error.message} hint={error.hint} />
      ) : null}
      {!view && !error ? <p className={styles.muted}>{t('common.loading')}</p> : null}
      {view?.sites.length === 0 && !error ? (
        <p className={styles.muted}>{t('dashboard.noSitesYet')}</p>
      ) : null}
      {view && view.sites.length > 0 ? (
        <ul className={styles.rows}>
          {view.sites.map((site) => (
            <li key={site.site.id} className={styles.row}>
              <span className={styles.identity}>
                <strong>{site.site.name}</strong>
                {site.folderExists ? (
                  <span className={styles.meta}>{siteKindLabel(site)}</span>
                ) : (
                  <Badge tone="danger">{t('sites.folderMissing')}</Badge>
                )}
              </span>
              <Button
                className={styles.address}
                size="sm"
                variant="ghost"
                disabled={!answering}
                onClick={() => void ipc.systemOpenUrl(site.url).catch(reportError)}
              >
                {site.url}
                <Icon name="arrow-up-right" size={14} />
              </Button>
            </li>
          ))}
        </ul>
      ) : null}
    </Card>
  );
}
