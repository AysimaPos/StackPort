import { useEffect } from 'react';
import { t } from '../../i18n';
import { formatDateTime } from '../../lib/format';
import { usePackagesStore } from '../../stores/packages';
import { notifyError, useToasts } from '../../stores/toasts';
import { Button } from '../Button/Button';
import { Icon } from '../Icon/Icon';
import styles from './CatalogBar.module.css';

interface CatalogBarProps {
  /** Blocks the refresh while something is working through the current catalog's versions. */
  disabled?: boolean;
}

/** The source of the package catalog and the one control that refreshes it. Shared by the
 *  Services page and the setup wizard so both show the same truth. */
export function CatalogBar({ disabled = false }: CatalogBarProps) {
  const info = usePackagesStore((s) => s.info);
  const refreshing = usePackagesStore((s) => s.refreshing);
  const refreshInfo = usePackagesStore((s) => s.refreshInfo);
  const refreshCatalog = usePackagesStore((s) => s.refreshCatalog);
  const push = useToasts((s) => s.push);

  useEffect(() => {
    refreshInfo().catch(notifyError);
  }, [refreshInfo]);

  const remote = info?.source === 'remote';
  const when = remote && info?.fetchedAt ? formatDateTime(info.fetchedAt) : null;

  const run = async () => {
    try {
      const { updated } = await refreshCatalog();
      push(
        updated
          ? { tone: 'ok', title: t('catalog.refreshed'), body: t('catalog.refreshedBody') }
          : { tone: 'info', title: t('catalog.current'), body: t('catalog.currentBody') },
      );
    } catch (e) {
      notifyError(e);
    }
  };

  return (
    <div className={styles.bar} role="group" aria-label={t('catalog.label')}>
      <div className={styles.status}>
        <span className={styles.source}>
          <Icon name={remote ? 'globe' : 'layers'} size={16} />
          {remote ? t('catalog.remote') : t('catalog.bundled')}
        </span>
        {when ? <span className={styles.when}>{t('catalog.fetched', { when })}</span> : null}
        {!remote ? <span className={styles.hint}>{t('catalog.bundledHint')}</span> : null}
      </div>
      <Button
        className={styles.action}
        size="sm"
        variant="secondary"
        disabled={disabled}
        loading={refreshing}
        onClick={() => void run()}
      >
        <Icon name="refresh" size={15} />
        {refreshing ? t('catalog.refreshing') : t('catalog.refresh')}
      </Button>
    </div>
  );
}
