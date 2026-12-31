import { useCallback, useEffect, useState } from 'react';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { PageHeader } from '../../components/PageHeader/PageHeader';
import { ValidationOutput } from '../../components/ValidationOutput/ValidationOutput';
import { t } from '../../i18n';
import { onSettingsChanged } from '../../lib/events';
import { ipc, toIpcError, type IpcError } from '../../lib/ipc';
import { useServiceList, useServicesStore } from '../../stores/services';
import { useSettingsStore } from '../../stores/settings';
import { notifyError, reportError, useToasts } from '../../stores/toasts';
import type { ConfigPatch, Consequence, PendingConsequence } from '../../types';
import { ConsequenceList } from './ConsequenceList';
import { consequenceLabel } from './consequenceLabel';
import { DangerZoneCard } from './DangerZoneCard';
import { GeneralCard } from './GeneralCard';
import { PackagesCard } from './PackagesCard';
import { PathCard } from './PathCard';
import { PortsCard } from './PortsCard';
import { StartupCard } from './StartupCard';
import { UninstallDialog } from './UninstallDialog';
import styles from './SettingsPage.module.css';

/** A step that did not run but is not a failure: a declined password dialog, and the MySQL
 *  restart the user has to make themselves (controller ruling Q5 — "yapılacak", not "başarısız"). */
const informational = (item: PendingConsequence) => item.cancelled || item.kind === 'mysqlRestartNeeded';

export function SettingsPage() {
  const view = useSettingsStore((s) => s.view);
  const saving = useSettingsStore((s) => s.saving);
  const pending = useSettingsStore((s) => s.pending);
  const run = useSettingsStore((s) => s.uninstallRun);
  const { loadView, clearPending, preview, update, setLoginItem, setPathIntegration, rerunSetup } =
    useSettingsStore.getState();
  const services = useServiceList();
  const push = useToasts((s) => s.push);
  const [loadError, setLoadError] = useState<IpcError | null>(null);
  const [applied, setApplied] = useState<Consequence[]>([]);
  const [uninstalling, setUninstalling] = useState(false);

  const reload = useCallback(() => {
    setLoadError(null);
    loadView().catch((e) => setLoadError(toIpcError(e)));
  }, [loadView]);

  useEffect(() => {
    // `pending` is the other half of the `applied` card below, which is local state and starts
    // empty on every mount; an unfinished save from an earlier visit must not come back alone.
    // Here rather than in `loadView`: `settings_update` emits `settings:changed` *before* it
    // answers, so the reload that event triggers can land after the save that filled `pending`.
    clearPending();
    reload();
    useServicesStore.getState().refresh().catch(notifyError);
  }, [clearPending, reload]);

  // Not every emitter of `settings:changed` answers with a fresh view (the tray, a boot pass, a
  // command run from another route), and these cards would go on rendering — and GeneralCard on
  // *saving* — a `view.config` that no longer matches the file.
  useEffect(() => {
    const un = onSettingsChanged(() => reload());
    return () => void un.then((f) => f());
  }, [reload]);

  /**
   * What the page shows after a save is the **save** result, never the preview's plan: the
   * executor plans again against the facts the save itself produced (controller ruling Q4).
   */
  const save = async (patch: ConfigPatch) => {
    try {
      const result = await update(patch);
      setApplied(result.consequences.filter((c) => result.applied.includes(c.kind)));
      if (result.pending.length === 0) push({ tone: 'ok', title: t('settings.saved') });
    } catch (e) {
      reportError(e);
    }
  };

  // The uninstall raises the store's own `saving` for the whole run, so handing that to the cards
  // as `loading` would put a spinner on three unrelated buttons and claim three saves are in
  // flight. While a run is going they are out of reach, not busy — and the danger zone is locked.
  const busyUninstalling = run !== null && !run.finished;
  const savingNow = saving && !busyUninstalling;

  const failure = loadError ? (
    // Above the cards, never instead of them: `loadView` leaves the last good view in place when
    // it rejects, and rendering that silently would let the user edit settings that are gone.
    <>
      <ValidationOutput
        title={t('common.loadFailed')}
        message={loadError.message}
        hint={loadError.hint}
        details={loadError.details}
      />
      <div className={styles.actions}>
        <Button onClick={reload}>{t('common.retry')}</Button>
      </div>
    </>
  ) : null;

  return (
    <div className={styles.page}>
      <PageHeader title={t('settings.title')} description={t('settings.description')} />
      {failure}
      {run ? (
        // A hidden run still has to be visible *somewhere*: this is how the dialog comes back,
        // and how a run that finished while it was hidden reports itself.
        <div className={styles.pending}>
          <ValidationOutput
            tone={run.finished && run.failed ? 'danger' : 'info'}
            title={
              !run.finished
                ? t('settings.uninstallRunning')
                : run.failed
                  ? t('settings.uninstallFailed')
                  : t('uninstall.finished')
            }
          />
          <div className={styles.actions}>
            <Button onClick={() => setUninstalling(true)}>{t('settings.uninstallShow')}</Button>
          </div>
        </div>
      ) : null}
      {view ? (
        <>
          {applied.length > 0 ? (
            <Card title={t('settings.appliedTitle')}>
              <ConsequenceList items={applied} />
            </Card>
          ) : null}
          {pending.length > 0 ? (
            <section className={styles.pending} aria-label={t('settings.pendingTitle')}>
              <h2 className={styles.subTitle}>{t('settings.pendingTitle')}</h2>
              {pending.map((item) => (
                <ValidationOutput
                  key={item.kind}
                  tone={informational(item) ? 'info' : 'danger'}
                  title={consequenceLabel(item.kind)}
                  message={item.reason}
                  hint={item.cancelled ? t('settings.pendingCancelled') : undefined}
                />
              ))}
              <p className={styles.hint}>{t('settings.pendingRetry')}</p>
            </section>
          ) : null}
          <div className={styles.columns}>
            <div className={styles.stack}>
              <GeneralCard view={view} saving={savingNow} locked={busyUninstalling} onSave={save} />
              <PathCard
                view={view}
                saving={savingNow}
                locked={busyUninstalling}
                onToggle={setPathIntegration}
              />
            </div>
            <div className={styles.stack}>
              <StartupCard
                view={view}
                services={services}
                busy={saving}
                onLoginItem={(enabled) => void setLoginItem(enabled).catch(reportError)}
                onAutostart={(id, enabled) =>
                  useServicesStore.getState().setAutostart(id, enabled).catch(reportError)
                }
              />
              <PortsCard
                view={view}
                saving={savingNow}
                locked={busyUninstalling}
                onPreview={preview}
                onSave={save}
              />
              <PackagesCard view={view} onReveal={(path) => void ipc.systemReveal(path).catch(reportError)} />
            </div>
          </div>
          <DangerZoneCard
            busy={busyUninstalling}
            onRerunSetup={() => void rerunSetup().catch(reportError)}
            onUninstall={() => setUninstalling(true)}
          />
        </>
      ) : loadError ? null : (
        <p className={styles.hint}>{t('common.loading')}</p>
      )}
      {/* Outside the `view` guard, like the banner that reopens it: a failed view load must never
          hide a running uninstall, and "Göster" must never be a button that does nothing. */}
      <UninstallDialog open={uninstalling} onClose={() => setUninstalling(false)} />
    </div>
  );
}
