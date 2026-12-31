import { useState } from 'react';
import { Button } from '../../components/Button/Button';
import { Modal } from '../../components/Modal/Modal';
import { t } from '../../i18n';
import { displayName } from '../../lib/names';
import { formatBytes } from '../../lib/format';
import { oldVersions, usePackagesStore } from '../../stores/packages';
import styles from './OldVersionsBar.module.css';

interface OldVersionsBarProps {
  onRemove: () => Promise<void>;
}

/** The versions updates left behind: what they occupy, and one way to be rid of all of them. */
export function OldVersionsBar({ onRemove }: OldVersionsBarProps) {
  const catalog = usePackagesStore((s) => s.catalog);
  const installing = usePackagesStore((s) => Object.keys(s.working).length > 0);
  const [confirming, setConfirming] = useState(false);
  const [removing, setRemoving] = useState(false);
  const old = oldVersions(catalog);
  if (old.length === 0) return null;

  const remove = async () => {
    setConfirming(false);
    setRemoving(true);
    try {
      await onRemove();
    } finally {
      setRemoving(false);
    }
  };

  return (
    <div className={styles.bar}>
      <p className={styles.summary}>
        {t('oldVersions.summary', {
          count: old.length,
          size: formatBytes(old.reduce((sum, v) => sum + v.bytes, 0)),
        })}
      </p>
      <Button size="sm" loading={removing} disabled={removing || installing} onClick={() => setConfirming(true)}>
        {t('oldVersions.remove')}
      </Button>
      <Modal
        open={confirming}
        title={t('oldVersions.remove')}
        onClose={() => setConfirming(false)}
        actions={
          <>
            <Button variant="ghost" onClick={() => setConfirming(false)}>
              {t('common.cancel')}
            </Button>
            <Button variant="danger" onClick={() => void remove()}>
              {t('oldVersions.delete')}
            </Button>
          </>
        }
      >
        <ul className={styles.list}>
          {old.map((v) => (
            <li key={`${v.entry.id}-${v.version}`} className={styles.item}>
              <span>{`${displayName(v.entry)} ${v.version}`}</span>
              <span className={styles.size}>{formatBytes(v.bytes)}</span>
            </li>
          ))}
        </ul>
        <p className={styles.note}>{t('oldVersions.confirm')}</p>
        {old.some((v) => v.entry.id === 'node') ? (
          <p className={styles.note}>{t('oldVersions.node')}</p>
        ) : null}
      </Modal>
    </div>
  );
}
