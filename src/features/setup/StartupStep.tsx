import { useEffect, useState } from 'react';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { EmptyState } from '../../components/EmptyState/EmptyState';
import { ValidationOutput } from '../../components/ValidationOutput/ValidationOutput';
import { t } from '../../i18n';
import { displayName } from '../../lib/names';
import { ipc, toIpcError, type IpcError } from '../../lib/ipc';
import { useServiceList, useServicesStore } from '../../stores/services';
import { useSettingsStore } from '../../stores/settings';
import { useSetupStore } from '../../stores/setup';
import { notifyError, reportError } from '../../stores/toasts';
import styles from './SetupWizard.module.css';

/**
 * When StackPort itself starts, and what it starts with. Both answers are optional: "Devam"
 * records the step as skipped and moves on. Flipping the login-item switch marks the step done
 * in the backend on its own, so this step never has to say "done" itself.
 */
export function StartupStep({ onNext, onBack }: { onNext: () => void; onBack?: () => void }) {
  const info = useSetupStore((s) => s.info);
  const view = useSettingsStore((s) => s.view);
  const saving = useSettingsStore((s) => s.saving);
  const { loadView, setLoginItem } = useSettingsStore.getState();
  const services = useServiceList();
  const [error, setError] = useState<IpcError | null>(null);

  useEffect(() => {
    loadView().catch((e) => setError(toIpcError(e)));
  }, [loadView]);

  useEffect(() => {
    useServicesStore.getState().refresh().catch(notifyError);
  }, []);

  // Like the system step: a step still pending is recorded as skipped in the background, and a
  // rejection there never blocks moving on — this whole step is optional by design.
  const continueClick = () => {
    if ((info?.setup?.autostart ?? 'pending') === 'pending')
      ipc.setupSkipStep('autostart').catch(notifyError);
    onNext();
  };

  const login = view?.loginItem ?? null;
  const setAutostart = (id: string, enabled: boolean) =>
    void useServicesStore.getState().setAutostart(id, enabled).catch(reportError);

  return (
    <div>
      <h1 className={styles.title}>{t('setup.startupTitle')}</h1>
      <p className={styles.description}>{t('setup.startupDescription')}</p>
      <div className={styles.cards}>
        <Card title={t('settings.startup')}>
          {login ? (
            <>
              {/* `supported` is false in a development build — there is no bundle to point a
                  LaunchAgent at — so the switch is disabled and the backend's own sentence says
                  why. That is a fact about this build, never an error. */}
              <label className={styles.login}>
                <input
                  type="checkbox"
                  checked={login.enabled}
                  disabled={!login.supported || saving}
                  onChange={(e) => void setLoginItem(e.target.checked).catch(reportError)}
                />
                {t('settings.loginItem')}
              </label>
              <p className={styles.hint}>{t('settings.loginItemHint')}</p>
              {!login.supported && login.reason ? <p className={styles.note}>{login.reason}</p> : null}
            </>
          ) : error ? (
            <ValidationOutput title={t('common.loadFailed')} message={error.message} hint={error.hint} />
          ) : (
            <p className={styles.hint}>{t('common.loading')}</p>
          )}
        </Card>
        <Card title={t('setup.startupServices')}>
          {services.length === 0 ? (
            <EmptyState title={t('services.noRuntimes')} />
          ) : (
            <div className={styles.checks}>
              {services.map((service) => (
                <label key={service.id} className={styles.check}>
                  <input
                    type="checkbox"
                    checked={service.autostart}
                    onChange={(e) => setAutostart(service.id, e.target.checked)}
                  />
                  {displayName(service)}
                </label>
              ))}
            </div>
          )}
        </Card>
      </div>
      <div className={styles.actions}>
        {onBack ? (
          <Button className={styles.back} variant="ghost" onClick={onBack}>
            {t('common.back')}
          </Button>
        ) : null}
        <Button variant="primary" onClick={continueClick}>
          {t('setup.startupNext')}
        </Button>
      </div>
    </div>
  );
}
