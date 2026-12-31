import { useState } from 'react';
import { Button } from '../../components/Button/Button';
import { t } from '../../i18n';
import styles from './UninstallQuestion.module.css';

interface UninstallQuestionProps {
  packageId: string;
  /** Settings and data belong to a version that stays, so there is nothing to choose. */
  keepsData: boolean;
  disabled: boolean;
  onCancel: () => void;
  onConfirm: (purgeData: boolean) => void;
}

/** Opens under the row it is about. What was ticked for one version says nothing about the next,
 *  so the choice lives and ends with the question. */
export function UninstallQuestion({ packageId, keepsData, disabled, onCancel, onConfirm }: UninstallQuestionProps) {
  const [purge, setPurge] = useState(false);
  return (
    <div className={styles.question}>
      {packageId === 'node' ? (
        <p className={styles.words}>{t('services.nodePackages')}</p>
      ) : keepsData ? (
        <p className={styles.words}>{t('services.dataKept')}</p>
      ) : (
        <label className={styles.words}>
          <input type="checkbox" checked={purge} onChange={(e) => setPurge(e.target.checked)} />
          {t(packageId === 'mysql' ? 'services.purgeDataMysql' : 'services.purgeData')}
        </label>
      )}
      <Button size="sm" variant="ghost" onClick={onCancel}>
        {t('common.cancel')}
      </Button>
      <Button size="sm" variant="danger" disabled={disabled} onClick={() => onConfirm(purge)}>
        {t('common.confirm')}
      </Button>
    </div>
  );
}
