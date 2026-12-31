import { Badge } from '../../components/Badge/Badge';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { EmptyState } from '../../components/EmptyState/EmptyState';
import { t } from '../../i18n';
import { displayName } from '../../lib/names';
import type { SettingsView } from '../../types';
import styles from './SettingsPage.module.css';

interface PackagesCardProps {
  view: SettingsView;
  onReveal: (path: string) => void;
}

/** Where StackPort lives and what is inside it — the answer to "did that install work?". */
export function PackagesCard({ view, onReveal }: PackagesCardProps) {
  return (
    <Card
      title={t('settings.about')}
      actions={
        <Button size="sm" onClick={() => onReveal(view.rootPath)}>
          {t('settings.reveal')}
        </Button>
      }
    >
      <dl className={styles.facts}>
        <dt>{t('settings.root')}</dt>
        <dd className={styles.detail}>{view.rootPath}</dd>
        <dt>{t('settings.appVersion')}</dt>
        <dd>{view.appVersion}</dd>
      </dl>
      <div className={styles.section}>
        <h3 className={styles.subTitle}>{t('settings.packages')}</h3>
        {view.packages.length === 0 ? (
          <EmptyState title={t('settings.packagesEmpty')} />
        ) : (
          <ul className={styles.rows}>
            {view.packages.map((entry) => (
              <li key={entry.id} className={styles.row}>
                <span className={styles.rowName}>{displayName(entry)}</span>
                {entry.installed.length === 0 ? (
                  <Badge>{t('settings.packageNone')}</Badge>
                ) : (
                  entry.installed.map((version) => (
                    <Badge key={version}>
                      {version}
                    </Badge>
                  ))
                )}
                {entry.latest ? (
                  <span className={styles.hint}>
                    {t('settings.packageLatest', { version: entry.latest })}
                  </span>
                ) : null}
              </li>
            ))}
          </ul>
        )}
      </div>
    </Card>
  );
}
