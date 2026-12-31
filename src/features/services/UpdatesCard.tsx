import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { t } from '../../i18n';
import { displayName } from '../../lib/names';
import { usePackagesStore } from '../../stores/packages';
import type { CatalogEntry } from '../../types';
import styles from './NoticeCard.module.css';
import { NoticeRow } from './NoticeRow';

interface UpdatesCardProps {
  onUpdate: (entry: CatalogEntry, version: string) => void;
}

/** Everything installed that has a newer version, in one place at the top of the page. */
export function UpdatesCard({ onUpdate }: UpdatesCardProps) {
  const catalog = usePackagesStore((s) => s.catalog);
  const rows = catalog.flatMap((entry) => entry.updates.map((update) => ({ entry, update })));
  if (rows.length === 0) return null;
  return (
    <Card
      title={t('updates.title')}
      description={t('updates.description')}
      label={t('updates.title')}
    >
      <ul className={styles.list}>
        {rows.map(({ entry, update }) => {
          const name = `${displayName(entry)} ${update.to}`;
          return (
            <NoticeRow
              key={`${entry.id}-${update.to}`}
              packageId={entry.id}
              version={update.to}
              name={displayName(entry)}
              detail={`${update.from} → ${update.to}`}
              progressLabel={name}
              actions={({ busy, running }) => (
                <Button
                  size="sm"
                  variant="tinted"
                  aria-label={t('updates.updateTo', { name })}
                  loading={running}
                  disabled={busy}
                  onClick={() => onUpdate(entry, update.to)}
                >
                  {t('updates.update')}
                </Button>
              )}
            />
          );
        })}
      </ul>
    </Card>
  );
}
