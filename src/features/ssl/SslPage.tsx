import { useCallback, useEffect, useState } from 'react';
import { Button } from '../../components/Button/Button';
import { PageHeader } from '../../components/PageHeader/PageHeader';
import { ValidationOutput } from '../../components/ValidationOutput/ValidationOutput';
import { t } from '../../i18n';
import { toIpcError, type IpcError } from '../../lib/ipc';
import { useSslStore } from '../../stores/ssl';
import { reportError, useToasts, type ToastTone } from '../../stores/toasts';
import { CaCard } from './CaCard';
import { DefaultCertCard } from './DefaultCertCard';
import { firefoxRemoveOutcome } from './firefoxRemoveOutcome';
import { FirefoxCard } from './FirefoxCard';
import { SiteCertsCard } from './SiteCertsCard';
import styles from './SslPage.module.css';

export function SslPage() {
  const view = useSslStore((s) => s.view);
  const saving = useSslStore((s) => s.saving);
  const { load, trust, untrust, applyFirefox, removeFirefox, regenerate, renewSite } = useSslStore.getState();
  const push = useToasts((s) => s.push);
  const [loadError, setLoadError] = useState<IpcError | null>(null);

  const reload = useCallback(() => {
    setLoadError(null);
    load().catch((e) => setLoadError(toIpcError(e)));
  }, [load]);

  useEffect(() => {
    reload();
  }, [reload]);

  const run = async (
    action: () => Promise<void>,
    successTitle: string,
    tone: ToastTone = 'ok',
  ): Promise<boolean> => {
    try {
      await action();
      push({ tone, title: successTitle });
      return true;
    } catch (e) {
      reportError(e);
      return false;
    }
  };

  // The CA may have been created on disk before the user dismissed the keychain dialog, so a
  // cancelled trust still needs a fresh `ssl_status` — otherwise the page is stuck showing "no CA
  // yet" for a CA that is actually sitting on disk, only untrusted.
  const onTrust = async (): Promise<boolean> => {
    try {
      await trust();
      push({ tone: 'ok', title: t('ssl.trustedToast') });
      return true;
    } catch (e) {
      reportError(e);
      if (toIpcError(e).kind === 'cancelled') reload();
      return false;
    }
  };

  const onRemoveFirefox = (): Promise<boolean> => {
    const { title, tone } = firefoxRemoveOutcome(view?.firefox.caInstalled ?? false);
    return run(() => removeFirefox(), title, tone);
  };

  // `ssl_renew_site` re-renders the site back to plain HTTP on the backend *before* a failed
  // re-issue is reported, so a rejection still needs a fresh `ssl_status` to show that reality —
  // not just a toast — even though the mutation itself failed.
  const onRenewSite = async (siteId: string): Promise<void> => {
    const domain = view?.siteCerts.find((c) => c.siteId === siteId)?.domain ?? '';
    try {
      await renewSite(siteId);
      push({ tone: 'ok', title: t('ssl.renewedToast', { domain }) });
    } catch (e) {
      reportError(e);
      reload();
    }
  };

  return (
    <div className={styles.page}>
      <PageHeader title={t('ssl.title')} description={t('ssl.description')} service="ssl" />
      {view ? (
        <>
          <div className={styles.columns}>
            <div className={styles.stack}>
              <CaCard
                view={view}
                saving={saving}
                onTrust={onTrust}
                onUntrust={() => run(() => untrust(), t('ssl.untrustedToast'))}
                onRegenerate={() => run(() => regenerate(), t('ssl.regeneratedToast'))}
              />
            </div>
            <div className={styles.stack}>
              <FirefoxCard
                firefox={view.firefox}
                saving={saving}
                onApply={() => run(() => applyFirefox(), t('ssl.firefoxAppliedToast'))}
                onRemove={onRemoveFirefox}
              />
              <DefaultCertCard
                cert={view.defaultCert}
                httpsPort={view.httpsPort}
                httpsActive={view.httpsActive}
              />
            </div>
          </div>
          <SiteCertsCard certs={view.siteCerts} saving={saving} onRenew={onRenewSite} />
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
