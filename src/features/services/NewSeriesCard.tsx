import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { t } from '../../i18n';
import { displayName } from '../../lib/names';
import { usePackagesStore } from '../../stores/packages';
import type { CatalogEntry } from '../../types';
import styles from './NoticeCard.module.css';
import { NoticeRow } from './NoticeRow';

interface NewSeriesCardProps {
  onInstall: (entry: CatalogEntry, version: string) => void;
  onDismiss: (entry: CatalogEntry, series: string) => void;
}

/** What installing the series changes for the user, which differs by package. */
const consequence = (id: string) => {
  if (id === 'php') return t('series.php');
  if (id === 'node') return t('series.node');
  return t('series.other');
};

/** New series of what is installed. Moving to one is a decision, so each can be waved off. */
export function NewSeriesCard({ onInstall, onDismiss }: NewSeriesCardProps) {
  const catalog = usePackagesStore((s) => s.catalog);
  const rows = catalog.flatMap((entry) => entry.newSeries.map((news) => ({ entry, news })));
  if (rows.length === 0) return null;
  return (
    <Card
      title={t('series.title')}
      description={t('series.description')}
      label={t('series.title')}
    >
      <ul className={styles.list}>
        {rows.map(({ entry, news }) => {
          const name = `${displayName(entry)} ${news.version}`;
          const series = `${displayName(entry)} ${news.series}`;
          return (
            <NoticeRow
              key={series}
              packageId={entry.id}
              version={news.version}
              name={series}
              detail={news.version}
              note={consequence(entry.id)}
              progressLabel={name}
              actions={({ busy, running }) => (
                <>
                  <Button
                    size="sm"
                    variant="ghost"
                    aria-label={t('series.dismissName', { name: series })}
                    disabled={busy}
                    onClick={() => onDismiss(entry, news.series)}
                  >
                    {t('series.dismiss')}
                  </Button>
                  <Button
                    size="sm"
                    variant="tinted"
                    aria-label={t('series.install', { name })}
                    loading={running}
                    disabled={busy}
                    onClick={() => onInstall(entry, news.version)}
                  >
                    {t('common.install')}
                  </Button>
                </>
              )}
            />
          );
        })}
      </ul>
    </Card>
  );
}
