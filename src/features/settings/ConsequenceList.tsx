import { Badge } from '../../components/Badge/Badge';
import { t } from '../../i18n';
import type { Consequence } from '../../types';
import { consequenceLabel } from './consequenceLabel';
import styles from './SettingsPage.module.css';

/** The shared renderer for a `Consequence[]`: the translated sentence, the backend's own detail
 *  verbatim in monospace, and a worded badge — never colour alone — where macOS will ask for a
 *  password. */
export function ConsequenceList({ items }: { items: Consequence[] }) {
  return (
    <ul className={styles.consequences}>
      {items.map((item, index) => (
        <li key={`${item.kind}-${index}`} className={styles.consequence}>
          <span>{consequenceLabel(item.kind)}</span>
          {item.detail ? <span className={styles.detail}>{item.detail}</span> : null}
          {item.needsAdmin ? <Badge tone="warn">{t('settings.consequencesAdmin')}</Badge> : null}
        </li>
      ))}
    </ul>
  );
}
