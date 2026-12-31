import { useCallback, useEffect, useState } from 'react';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { EmptyState } from '../../components/EmptyState/EmptyState';
import { PageHeader } from '../../components/PageHeader/PageHeader';
import { StateLabel } from '../../components/StateLabel/StateLabel';
import { ValidationOutput } from '../../components/ValidationOutput/ValidationOutput';
import { t } from '../../i18n';
import { toIpcError, type IpcError } from '../../lib/ipc';
import { useNginxConfigStore } from '../../stores/nginxConfig';
import { runServiceAction } from '../../stores/serviceActions';
import { useServicesStore } from '../../stores/services';
import { notifyError, useToasts } from '../../stores/toasts';
import type { NginxSaveResult } from '../../types';
import { CustomHttpEditor } from './CustomHttpEditor';
import { GeneratedPreview } from './GeneratedPreview';
import { NginxSettingsForm } from './NginxSettingsForm';
import styles from './NginxPage.module.css';

const isValidation = (e: IpcError) => e.kind === 'configInvalid' || e.kind === 'invalidInput';

export function NginxPage() {
  const view = useNginxConfigStore((s) => s.view);
  const saving = useNginxConfigStore((s) => s.saving);
  const { load, saveSettings, saveCustomHttp, test } = useNginxConfigStore.getState();
  const status = useServicesStore((s) => s.byId['nginx']);
  const busy = useServicesStore((s) => s.busy['nginx'] ?? false);
  const push = useToasts((s) => s.push);
  const [error, setError] = useState<IpcError | null>(null);
  const [testOutput, setTestOutput] = useState<string | null>(null);
  const [testing, setTesting] = useState(false);
  // Without this the page sat on "Yükleniyor…" forever whenever the first read failed.
  const [loadError, setLoadError] = useState<IpcError | null>(null);

  // A first read that failed usually means the whole backend was busy, so the status card is
  // exactly as stale as the config: the retry asks for both.
  const reload = useCallback(() => {
    setLoadError(null);
    load().catch((e) => setLoadError(toIpcError(e)));
    useServicesStore.getState().refresh().catch(notifyError);
  }, [load]);

  useEffect(() => {
    reload();
  }, [reload]);

  /**
   * A failure *after* the persist arrives as `reloadError`, carrying the kind it was raised with
   * — nothing is normalised at the seam. The single branch is on that kind: `configInvalid` means
   * the file the user just wrote was refused and is not in effect ("kaydedildi ama uygulanamadı");
   * any other kind means the render was fine and the reload itself failed, so the reload wording
   * stays and the error's own message goes under it rather than being hidden behind a
   * config-shaped sentence. `reloaded === false` with no error is simply "nothing was running".
   */
  const report = (result: NginxSaveResult) => {
    if (result.reloaded) push({ tone: 'ok', title: t('nginx.savedReloaded') });
    else if (result.reloadError)
      push({
        tone: 'warn',
        title:
          result.reloadError.kind === 'configInvalid'
            ? t('nginx.savedNotApplied')
            : t('nginx.savedReloadFailed'),
        body: result.reloadError.hint,
        details: [result.reloadError.message, result.reloadError.details].filter(Boolean).join('\n'),
      });
    else push({ tone: 'info', title: t('nginx.savedNotRunning') });
  };
  const run = async (action: () => Promise<NginxSaveResult>): Promise<boolean> => {
    try {
      report(await action());
      setError(null);
      setTestOutput(null);
      return true;
    } catch (e) {
      const err = toIpcError(e);
      setTestOutput(null);
      if (isValidation(err)) setError(err);
      else notifyError(err);
      return false;
    }
  };
  const onTest = async () => {
    setTesting(true);
    try {
      setTestOutput(await test());
      setError(null);
    } catch (e) {
      const err = toIpcError(e);
      if (isValidation(err)) {
        setError(err);
        setTestOutput(null);
      } else notifyError(err);
    } finally {
      setTesting(false);
    }
  };
  const actions = (
    <>
      <Button onClick={() => void onTest()} disabled={!view?.installed || testing} loading={testing}>{t('nginx.test')}</Button>
      <Button onClick={() => void runServiceAction('nginx', 'reload')} disabled={!status || status.state !== 'running' || busy}>{t('nginx.reload')}</Button>
    </>
  );
  if (view && !view.installed)
    return (
      <div className={styles.page}>
        <PageHeader title={t('nginx.title')} description={t('nginx.description')} service="nginx" />
        <EmptyState title={t('nginx.notInstalled')} />
      </div>
    );
  return (
    <div className={styles.page}>
      <PageHeader title={t('nginx.title')} description={t('nginx.description')} service="nginx" actions={actions} />
      {view ? (
        <>
          <Card title={t('nginx.status')}>
            <dl className={styles.facts}>
              <dt>{t('nginx.stateLabel')}</dt>
              <dd>
                <StateLabel state={status?.state ?? 'stopped'} />
              </dd>
              <dt>{t('nginx.httpPort')}</dt>
              <dd>{view.httpPort}</dd>
            </dl>
          </Card>
          {error ? (
            <ValidationOutput title={t('nginx.validationFailed')} message={error.message} hint={error.hint} details={error.details} />
          ) : null}
          {testOutput !== null ? (
            <ValidationOutput tone="info" title={t('nginx.testOutput')} details={testOutput} />
          ) : null}
          <div className={styles.grid}>
            <NginxSettingsForm key={JSON.stringify(view.settings)} settings={view.settings} saving={saving} onSave={(s) => run(() => saveSettings(s))} />
            <CustomHttpEditor key={view.customHttp} text={view.customHttp} path={view.customPath} saving={saving} onSave={(text) => run(() => saveCustomHttp(text))} />
          </div>
          <GeneratedPreview files={view.generated} />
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
