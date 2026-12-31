import { useEffect, useRef } from 'react';
import { AppRouter } from './router';
import { useTheme } from './useTheme';
import { ConfirmHost } from '../components/ConfirmDialog/ConfirmHost';
import { ToastHost } from '../components/Toast/ToastHost';
import { SetupWizard } from '../features/setup/SetupWizard';
import { getLanguage, setLanguage } from '../i18n';
import {
  onAppError,
  onJobUpdate,
  onPackagesChanged,
  onServiceStatus,
  onSettingsChanged,
} from '../lib/events';
import { cancelJobWaits, useJobsStore } from '../stores/jobs';
import { usePackagesStore } from '../stores/packages';
import { rewordStores } from '../stores/reword';
import { useServicesStore } from '../stores/services';
import { useSettingsStore } from '../stores/settings';
import { useSetupStore } from '../stores/setup';
import { notifyError, reportError } from '../stores/toasts';
import styles from './App.module.css';

export function App() {
  const info = useSetupStore((s) => s.info);
  const loadSetup = useSetupStore((s) => s.load);
  const config = useSettingsStore((s) => s.config);
  const loadSettings = useSettingsStore((s) => s.load);
  useTheme(config?.theme ?? 'system');

  useEffect(() => {
    loadSetup().catch(notifyError);
    const unlisteners = [
      onJobUpdate(useJobsStore.getState().applyUpdate),
      onServiceStatus(useServicesStore.getState().apply),
      // Installing or removing a package adds or drops supervisor slots, and nothing
      // announces that per service. Subscribed once here, app-wide, so the Dashboard sees
      // the change too and not only the Services page that happens to be mounted. The background
      // check announces a newer catalog the same way.
      onPackagesChanged(() => {
        useServicesStore.getState().refresh().catch(notifyError);
        usePackagesStore.getState().refresh().catch(notifyError);
        usePackagesStore.getState().refreshInfo().catch(notifyError);
      }),
      onSettingsChanged(() => {
        loadSetup().catch(notifyError);
        loadSettings().catch(notifyError);
      }),
      // A failure with no command to reject it: a service that would not autostart, a configure
      // pass that failed at boot. Without this it is only a line in a log file nobody reads.
      // Routed through `reportError` so the payload's kind picks the tone: a declined admin
      // prompt is a notice, a crashed service is an error.
      onAppError(reportError),
    ];
    return () => {
      unlisteners.forEach((p) => void p.then((f) => f()));
    };
  }, [loadSetup, loadSettings]);

  useEffect(() => {
    if (!info?.configured) return;
    loadSettings().catch(notifyError);
    // The sidebar counts the waiting updates on every page.
    usePackagesStore.getState().refresh().catch(notifyError);
  }, [info?.configured, loadSettings]);

  // No timer may outlive the tree. A page that starts a job (a package install, a doctor fix)
  // arms a thirty-minute `waitForJob` timeout; without this it would still be ticking — and
  // then fire into a store nobody is watching — long after the tree is gone.
  useEffect(() => cancelJobWaits, []);

  const language = config?.language ?? info?.language;
  if (language && getLanguage() !== language) setLanguage(language);

  const shown = useRef(language);
  useEffect(() => {
    const before = shown.current;
    shown.current = language;
    if (before && before !== language) rewordStores().catch(notifyError);
  }, [language]);

  // Without words: which language they should be in is part of what is being loaded.
  if (!info) return <div className={styles.loading} data-testid="app" aria-busy="true" />;
  const needsSetup = !info.configured || !info.setup?.completed;
  return (
    <div data-testid="app" className={styles.app} key={language}>
      {needsSetup ? <SetupWizard /> : <AppRouter />}
      <ConfirmHost />
      <ToastHost />
    </div>
  );
}
