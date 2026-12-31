import { useCallback, useEffect, useState } from 'react';
import { Button } from '../../components/Button/Button';
import { PageHeader } from '../../components/PageHeader/PageHeader';
import { ValidationOutput } from '../../components/ValidationOutput/ValidationOutput';
import { t } from '../../i18n';
import { onServiceStatus } from '../../lib/events';
import { toIpcError, type IpcError } from '../../lib/ipc';
import { useDnsStore } from '../../stores/dns';
import { useServicesStore } from '../../stores/services';
import { notifyError, reportError, useToasts } from '../../stores/toasts';
import { DnsServerCard } from './DnsServerCard';
import { DnsTestCard } from './DnsTestCard';
import { DnsTldsCard } from './DnsTldsCard';
import styles from './DnsPage.module.css';

export function DnsPage() {
  const view = useDnsStore((s) => s.view);
  const saving = useDnsStore((s) => s.saving);
  const test = useDnsStore((s) => s.test);
  const { load, installResolvers, addTld, removeTld, runTest } = useDnsStore.getState();
  const push = useToasts((s) => s.push);
  const [loadError, setLoadError] = useState<IpcError | null>(null);

  const reload = useCallback(() => {
    setLoadError(null);
    load().catch((e) => setLoadError(toIpcError(e)));
  }, [load]);

  useEffect(() => {
    reload();
    useServicesStore.getState().refresh().catch(notifyError);
  }, [reload]);

  // Start/stop/restart triggered from this page, from the Services page, or by the supervisor's
  // own restart policy all funnel through the same service:status event; a fresh dns_status is
  // the only way to know whether the port or the resolver picture changed as a result.
  useEffect(() => {
    const un = onServiceStatus((status) => {
      if (status.id === 'dns') reload();
    });
    return () => void un.then((f) => f());
  }, [reload]);

  const dnsStatus = useServicesStore((s) => s.byId['dns']);
  const busy = useServicesStore((s) => s.busy['dns'] ?? false);

  // The whole-page service controls live in the sticky header, the way Nginx's test/reload do;
  // the DnsServerCard is left to state alone. Same fallback the card used for the status itself.
  const server = dnsStatus ?? view?.service ?? null;
  const transitional = server ? server.state === 'starting' || server.state === 'stopping' : false;
  const disabled = busy || transitional || saving;
  const runService = (action: (id: string) => Promise<unknown>) => {
    if (server) void action(server.id).catch(notifyError);
  };
  const serviceActions = server ? (
    server.state === 'running' ? (
      <>
        <Button onClick={() => runService(useServicesStore.getState().restart)} disabled={disabled}>
          {t('dns.restart')}
        </Button>
        <Button onClick={() => runService(useServicesStore.getState().stop)} disabled={disabled}>
          {t('dns.stop')}
        </Button>
      </>
    ) : (
      <Button
        variant="primary"
        onClick={() => runService(useServicesStore.getState().start)}
        disabled={disabled}
        loading={busy}
      >
        {t('dns.start')}
      </Button>
    )
  ) : undefined;

  const run = async (action: () => Promise<void>, successTitle?: string): Promise<boolean> => {
    try {
      await action();
      if (successTitle) push({ tone: 'ok', title: successTitle });
      return true;
    } catch (e) {
      reportError(e);
      return false;
    }
  };

  const onRunTest = async (host: string) => {
    try {
      await runTest(host);
    } catch (e) {
      reportError(e);
    }
  };

  return (
    <div className={styles.page}>
      <PageHeader
        title={t('dns.title')}
        description={t('dns.description')}
        service="dns"
        actions={serviceActions}
      />
      {view ? (
        <div className={styles.columns}>
          <div className={styles.stack}>
            <DnsServerCard service={dnsStatus ?? view.service} port={view.port} />
            <DnsTestCard tlds={view.tlds} saving={saving} test={test} onRunTest={onRunTest} />
          </div>
          <div className={styles.stack}>
            <DnsTldsCard
              tlds={view.tlds}
              resolverDir={view.resolverDir}
              resolverContent={view.resolverContent}
              saving={saving}
              onInstallResolvers={() => run(() => installResolvers(), t('dns.installed'))}
              onAddTld={(tld) => run(() => addTld(tld), t('dns.added', { tld }))}
              onRemoveTld={(tld) => run(() => removeTld(tld), t('dns.removed', { tld }))}
            />
          </div>
        </div>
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
