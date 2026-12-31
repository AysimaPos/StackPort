import { useState } from 'react';
import { Card } from '../../components/Card/Card';
import { EmptyState } from '../../components/EmptyState/EmptyState';
import { t } from '../../i18n';
import { displayName } from '../../lib/names';
import type { ServiceStatus, SettingsView } from '../../types';
import styles from './SettingsPage.module.css';

interface StartupCardProps {
  view: SettingsView;
  services: ServiceStatus[];
  busy: boolean;
  onLoginItem: (enabled: boolean) => void;
  /** Resolves when the backend has answered — never rejects (the page reports it). */
  onAutostart: (id: string, enabled: boolean) => Promise<void>;
}

/**
 * When and with what StackPort starts. `loginItem.supported` is false in a development build —
 * there is no bundle to point a LaunchAgent at — so the switch is disabled and the backend's own
 * sentence explains it. That is a fact about this build, never an error.
 */
export function StartupCard({ view, services, busy, onLoginItem, onAutostart }: StartupCardProps) {
  const login = view.loginItem;
  // Per service, so a double click cannot send two `services_set_autostart` for the same slot.
  const [pending, setPending] = useState<string[]>([]);
  const toggle = async (id: string, enabled: boolean) => {
    setPending((ids) => [...ids, id]);
    try {
      await onAutostart(id, enabled);
    } finally {
      setPending((ids) => ids.filter((x) => x !== id));
    }
  };
  return (
    <Card title={t('settings.startup')}>
      <label className={styles.lead}>
        <input
          type="checkbox"
          checked={login.enabled}
          disabled={!login.supported || busy}
          onChange={(e) => onLoginItem(e.target.checked)}
        />
        {t('settings.loginItem')}
      </label>
      <p className={styles.hint}>{t('settings.loginItemHint')}</p>
      {!login.supported && login.reason ? <p className={styles.note}>{login.reason}</p> : null}
      <fieldset className={styles.fieldset}>
        <legend className={styles.subTitle}>{t('settings.servicesTitle')}</legend>
        <p className={styles.hint}>{t('settings.servicesHint')}</p>
        {services.length === 0 ? (
          <EmptyState title={t('services.noRuntimes')} />
        ) : (
          <div className={styles.checks}>
            {services.map((service) => (
              <label key={service.id} className={styles.check}>
                <input
                  type="checkbox"
                  checked={service.autostart}
                  disabled={pending.includes(service.id)}
                  onChange={(e) => void toggle(service.id, e.target.checked)}
                />
                {displayName(service)}
              </label>
            ))}
          </div>
        )}
      </fieldset>
    </Card>
  );
}
