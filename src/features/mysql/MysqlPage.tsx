import { useCallback, useEffect, useRef, useState } from 'react';
import { Badge } from '../../components/Badge/Badge';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { EmptyState } from '../../components/EmptyState/EmptyState';
import { PageHeader } from '../../components/PageHeader/PageHeader';
import { StateLabel } from '../../components/StateLabel/StateLabel';
import { ValidationOutput } from '../../components/ValidationOutput/ValidationOutput';
import { unsavedQuestion } from '../../app/leaveGuard';
import { t } from '../../i18n';
import { formatBytes } from '../../lib/format';
import { toIpcError, type IpcError } from '../../lib/ipc';
import { askUser } from '../../stores/confirm';
import { useDirtyStore } from '../../stores/dirty';
import { useMysqlConfigStore } from '../../stores/mysqlConfig';
import { runServiceAction } from '../../stores/serviceActions';
import { useServicesStore } from '../../stores/services';
import { notifyError, useToasts } from '../../stores/toasts';
import type { MysqlSaveResult } from '../../types';
import { ConnectionCard } from './ConnectionCard';
import { DatabasesCard } from './DatabasesCard';
import { MyCnfEditor } from './MyCnfEditor';
import { MysqlSettingsForm } from './MysqlSettingsForm';
import { PasswordCard } from './PasswordCard';
import styles from './MysqlPage.module.css';

/** Errors the validators produce belong next to the form; everything else is a toast. */
const isValidation = (e: IpcError) => e.kind === 'configInvalid' || e.kind === 'invalidInput';

export function MysqlPage() {
  const view = useMysqlConfigStore((s) => s.view);
  const saving = useMysqlConfigStore((s) => s.saving);
  const { load, saveSettings, saveCnf, changePassword, resetPassword, createDatabase, dropDatabase } =
    useMysqlConfigStore.getState();
  const push = useToasts((s) => s.push);
  const [error, setError] = useState<IpcError | null>(null);
  const [changeError, setChangeError] = useState<IpcError | null>(null);
  const [resetError, setResetError] = useState<IpcError | null>(null);
  // A failed first load used to fall through to "not installed", which is a different (and
  // wrong) story; the page now shows what went wrong and offers to ask again.
  const [loadError, setLoadError] = useState<IpcError | null>(null);
  const [restartRequired, setRestartRequired] = useState(false);

  const reload = useCallback(() => {
    setLoadError(null);
    load().catch((e) => setLoadError(toIpcError(e)));
  }, [load]);

  useEffect(() => {
    reload();
    useServicesStore.getState().refresh().catch(notifyError);
  }, [reload]);

  // Only one series is ever pinned/installed at a time (Task 7: MySQL 8.4.11), so this is a
  // stable id even before the view has loaded.
  const serviceId = `mysql-${view?.series ?? '8.4'}`;
  const status = useServicesStore((s) => s.byId[serviceId]);
  const busy = useServicesStore((s) => s.busy[serviceId] ?? false);
  const state = status?.state ?? (view?.running ? 'running' : 'stopped');
  const running = state === 'running';
  const transitional = state === 'starting' || state === 'stopping';
  const canReset = !running && !transitional;
  // Two sources, one banner: the view's flag is derived from the live my.cnf's mtime and so
  // survives a reload (or another window's save), while the page-local flag is the immediate
  // feedback for a save this page just made, before the reloaded view catches up.
  const needsRestart = restartRequired || (view?.restartRequired ?? false);

  // `transition` below already reloads after a transition *this page* causes; this
  // additionally covers one caused elsewhere (the Services page, or the supervisor's own restart
  // policy bringing mysqld back up) by reacting to the services store itself. Waits for the first
  // real view before it starts comparing, so the initial "unknown -> whatever it actually is"
  // settle right after mount is never mistaken for a live transition.
  const wasRunning = useRef<boolean | null>(null);
  useEffect(() => {
    if (!view) return;
    if (wasRunning.current !== null && wasRunning.current !== running) reload();
    wasRunning.current = running;
  }, [view, running, reload]);

  const report = (result: MysqlSaveResult) => {
    push({ tone: 'ok', title: t('mysql.saved') });
    setRestartRequired(result.restartRequired);
  };
  /**
   * The single funnel every settings/my.cnf save goes through. `sibling` names the *other*
   * editor of the same file (the settings form and the raw editor are both keyed on
   * `view.cnf`/`view.settings`, so a save from one remounts the other and throws its draft away);
   * declining leaves everything exactly as it was.
   */
  const run = async (action: () => Promise<MysqlSaveResult>, sibling?: string): Promise<boolean> => {
    if (sibling && useDirtyStore.getState().flags[sibling] && !(await askUser(unsavedQuestion())))
      return false;
    try {
      report(await action());
      setError(null);
      return true;
    } catch (e) {
      const err = toIpcError(e);
      if (isValidation(err)) setError(err);
      else notifyError(err);
      return false;
    }
  };

  const runPassword = async (
    action: () => Promise<void>,
    successTitle: string,
    setLocalError: (e: IpcError | null) => void,
  ): Promise<boolean> => {
    try {
      await action();
      setLocalError(null);
      push({ tone: 'ok', title: successTitle });
      return true;
    } catch (e) {
      setLocalError(toIpcError(e));
      return false;
    }
  };

  const runDb = async (action: () => Promise<void>, successTitle: string): Promise<boolean> => {
    try {
      await action();
      push({ tone: 'ok', title: successTitle });
      return true;
    } catch (e) {
      notifyError(e);
      return false;
    }
  };

  // The view is read again once a transition settles: `databases`, `connection.passwordSet` and
  // `dataDirSize` all depend on whether mysqld is actually up, and only a fresh `mysql_get_view`
  // (not the services-store status alone) can tell.
  const transition = (action: 'start' | 'stop' | 'restart') => () =>
    void runServiceAction(serviceId, action).then((ok) => {
      if (!ok) return;
      // A fresh start always applies whatever my.cnf is on disk right now.
      if (action !== 'stop') setRestartRequired(false);
      reload();
    });

  // The whole-page service controls live in the sticky header, the way Nginx's test/reload do;
  // the Durum card is left to state alone.
  const serviceActions = view ? (
    running ? (
      <>
        <Button onClick={transition('stop')} disabled={busy || transitional || saving}>
          {t('mysql.stop')}
        </Button>
        {/* The restart-required banner in the Durum card already offers a restart control while it
            is showing; a second "Yeniden başlat" button would be redundant and would collide with
            it for anyone (or any test) locating it by its label. */}
        {!needsRestart ? (
          <Button onClick={transition('restart')} disabled={busy || transitional || saving}>
            {t('mysql.restart')}
          </Button>
        ) : null}
      </>
    ) : (
      <Button
        variant="primary"
        onClick={transition('start')}
        disabled={busy || transitional || saving}
        loading={busy}
      >
        {t('mysql.start')}
      </Button>
    )
  ) : undefined;

  if (view && !view.installed)
    return (
      <div className={styles.page}>
        <PageHeader title={t('mysql.title')} description={t('mysql.description')} service="mysql" />
        <EmptyState title={t('mysql.notInstalled')} />
      </div>
    );

  return (
    <div className={styles.page}>
      <PageHeader
        title={t('mysql.title')}
        description={t('mysql.description')}
        service="mysql"
        actions={serviceActions}
      />
      {view ? (
        <>
          <Card
            title={t('mysql.status')}
            actions={view.version ? <Badge>{view.version}</Badge> : null}
          >
            <dl className={styles.facts}>
              <dt>{t('mysql.stateLabel')}</dt>
              <dd>
                <StateLabel state={state} />
              </dd>
              <dt>{t('mysql.port')}</dt>
              <dd>{view.port}</dd>
              <dt>{t('mysql.dataDirSize')}</dt>
              <dd>{formatBytes(view.dataDirSize)}</dd>
            </dl>
            {needsRestart && running ? (
              <div className={styles.banner} role="status">
                <span>{t('mysql.restartRequired')}</span>
                <Button
                  size="sm"
                  onClick={transition('restart')}
                  disabled={busy || transitional || saving}
                  loading={busy}
                >
                  {t('mysql.restart')}
                </Button>
              </div>
            ) : null}
          </Card>
          {error ? (
            <ValidationOutput
              title={t('mysql.validationFailed')}
              message={error.message}
              hint={error.hint}
              details={error.details}
            />
          ) : null}
          <div className={styles.grid}>
            <ConnectionCard connection={view.connection} phpmyadminUrl={view.phpmyadminUrl} />
            <PasswordCard
              canReset={canReset}
              saving={saving}
              changeError={changeError}
              resetError={resetError}
              onChangePassword={(current, next) =>
                runPassword(() => changePassword(current, next), t('mysql.passwordChanged'), setChangeError)
              }
              onResetPassword={(next) =>
                runPassword(() => resetPassword(next), t('mysql.resetDone'), setResetError)
              }
              onClearChangeError={() => setChangeError(null)}
              onClearResetError={() => setResetError(null)}
            />
          </div>
          <DatabasesCard
            databases={view.databases}
            running={running}
            databasesError={view.databasesError}
            saving={saving}
            onCreate={(name) => runDb(() => createDatabase(name), t('mysql.dbCreated', { name }))}
            onDrop={(name) => runDb(() => dropDatabase(name), t('mysql.dbDropped', { name }))}
          />
          <div className={styles.editorGrid}>
            <MysqlSettingsForm
              key={JSON.stringify(view.settings)}
              settings={view.settings}
              saving={saving}
              onSave={(s) => run(() => saveSettings(s), 'mysql-cnf')}
            />
            <MyCnfEditor
              key={view.cnf}
              cnf={view.cnf}
              cnfPath={view.cnfPath}
              saving={saving}
              onSave={(text) => run(() => saveCnf(text), 'mysql-settings')}
            />
          </div>
        </>
      ) : loadError ? (
        <>
          <ValidationOutput
            title={t('common.loadFailed')}
            message={loadError.message}
            hint={loadError.hint}
            details={loadError.details}
          />
          <div className={styles.retry}>
            <Button onClick={reload}>{t('common.retry')}</Button>
          </div>
        </>
      ) : (
        <p className={styles.hint}>{t('common.loading')}</p>
      )}
    </div>
  );
}
