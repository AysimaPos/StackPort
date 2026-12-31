import { useState } from 'react';
import { Button } from '../../components/Button/Button';
import { t } from '../../i18n';
import { useSetupStore } from '../../stores/setup';
import { notifyError } from '../../stores/toasts';
import styles from './SetupWizard.module.css';

/** Where "İlk siteni ekle" lands: the Sites page opens its add form when it sees this parameter. */
const ADD_SITE = '#/sites?add=1';

export function DoneStep({ onBack }: { onBack?: () => void }) {
  const complete = useSetupStore((s) => s.complete);
  /** Which button is finishing, so only that one spins while both stay out of reach. */
  const [busy, setBusy] = useState<'addSite' | 'openApp' | null>(null);
  /**
   * `hash` is where the router should be standing when the wizard disappears. The app swaps the
   * wizard for the router the moment `setup.completed` turns true, so the hash has to be right
   * **before** the answer lands — otherwise the user sees the dashboard for a blink first.
   */
  const finish = async (which: 'addSite' | 'openApp', hash?: string) => {
    setBusy(which);
    const previous = window.location.hash;
    if (hash) window.location.hash = hash;
    try {
      await complete();
    } catch (e) {
      // The wizard stays open, so the hand-off has to be undone with it.
      if (hash) window.location.hash = previous;
      notifyError(e);
      setBusy(null);
    }
  };
  return (
    <div>
      <h1 className={styles.title}>{t('setup.doneTitle')}</h1>
      <p className={styles.description}>{t('setup.doneSummary')}</p>
      <div className={styles.actions}>
        {onBack ? (
          <Button className={styles.back} variant="ghost" disabled={busy !== null} onClick={onBack}>
            {t('common.back')}
          </Button>
        ) : null}
        <Button loading={busy === 'openApp'} disabled={busy !== null} onClick={() => void finish('openApp')}>
          {t('setup.openApp')}
        </Button>
        <Button
          variant="primary"
          loading={busy === 'addSite'}
          disabled={busy !== null}
          onClick={() => void finish('addSite', ADD_SITE)}
        >
          {t('setup.addFirstSite')}
        </Button>
      </div>
    </div>
  );
}
