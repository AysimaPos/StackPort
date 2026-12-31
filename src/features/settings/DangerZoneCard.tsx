import { useState } from 'react';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { Modal } from '../../components/Modal/Modal';
import { t } from '../../i18n';
import styles from './SettingsPage.module.css';

interface DangerZoneCardProps {
  /** An uninstall is in flight: neither action may be started on top of it. */
  busy: boolean;
  onRerunSetup: () => void;
  onUninstall: () => void;
}

/**
 * The two actions that replace or remove the whole application. Re-running the setup swaps the
 * entire window for the wizard, which is startling without a warning, so it confirms first; the
 * uninstall has a dialog of its own.
 *
 * Both are locked while an uninstall runs. The wizard would replace the whole window — and with
 * it the banner and the dialog, the only two surfaces the run has — while the uninstall carried
 * on deleting the root behind it; a second uninstall is what the backend's own guard refuses.
 */
export function DangerZoneCard({ busy, onRerunSetup, onUninstall }: DangerZoneCardProps) {
  const [confirming, setConfirming] = useState(false);
  return (
    <Card title={t('settings.danger')} className={styles.danger}>
      <div className={styles.dangerRow}>
        <p className={styles.hint}>{t('settings.rerunSetupHint')}</p>
        <Button disabled={busy} onClick={() => setConfirming(true)}>
          {t('settings.rerunSetup')}
        </Button>
      </div>
      <div className={styles.dangerRow}>
        <p className={styles.hint}>{t('settings.uninstallHint')}</p>
        <Button variant="danger" disabled={busy} onClick={onUninstall}>
          {t('settings.uninstall')}
        </Button>
      </div>
      {busy ? <p className={styles.hint}>{t('settings.dangerBusy')}</p> : null}
      <Modal
        open={confirming}
        title={t('settings.rerunSetup')}
        onClose={() => setConfirming(false)}
        actions={
          <>
            <Button variant="ghost" onClick={() => setConfirming(false)}>
              {t('common.cancel')}
            </Button>
            <Button
              variant="primary"
              onClick={() => {
                setConfirming(false);
                onRerunSetup();
              }}
            >
              {t('common.confirm')}
            </Button>
          </>
        }
      >
        <p>{t('settings.rerunSetupConfirm')}</p>
      </Modal>
    </Card>
  );
}
