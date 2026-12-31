import { Badge } from '../../components/Badge/Badge';
import { Card } from '../../components/Card/Card';
import { t } from '../../i18n';
import styles from './PhpPage.module.css';

export function ExtensionList({ extensions, version }: { extensions: string[]; version: string }) {
  return (
    <Card
      className={styles.wide}
      title={t('php.extensions')}
      actions={<Badge>{version}</Badge>}
      description={t('php.extensionsHint')}
    >
      <ul className={styles.extensions} aria-label={t('php.extensions')}>
        {extensions.map((ext) => (
          <li key={ext}>
            <Badge>{ext}</Badge>
          </li>
        ))}
      </ul>
    </Card>
  );
}
