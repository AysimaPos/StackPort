import { useEffect, useState } from 'react';
import { Button } from '../../components/Button/Button';
import { Icon } from '../../components/Icon/Icon';
import { PageHeader } from '../../components/PageHeader/PageHeader';
import { Skeleton } from '../../components/Skeleton/Skeleton';
import { t } from '../../i18n';
import { ipc, toIpcError, type IpcError } from '../../lib/ipc';
import { usePackagesStore } from '../../stores/packages';
import { useServiceList, useServicesStore } from '../../stores/services';
import { useSettingsStore } from '../../stores/settings';
import { useSitesStore } from '../../stores/sites';
import { reportError } from '../../stores/toasts';
import type { Ports, SystemInfo } from '../../types';
import { DashboardDoctorCard } from './DashboardDoctorCard';
import styles from './DashboardPage.module.css';
import { RequestRoute } from './RequestRoute';
import { ServicesSummaryCard } from './ServicesSummaryCard';
import { SitesSummaryCard } from './SitesSummaryCard';
import { SystemCard } from './SystemCard';

/** Until the settings arrive; the same numbers as `Ports::default` in Rust. */
const defaultPorts: Ports = { http: 80, https: 443, mysql: 3306, dns: 35353 };

export function DashboardPage() {
  const [system, setSystem] = useState<SystemInfo | null>(null);
  const [sitesError, setSitesError] = useState<IpcError | null>(null);
  const catalog = usePackagesStore((state) => state.catalog);
  const refreshPackages = usePackagesStore((state) => state.refresh);
  const services = useServiceList();
  const refreshServices = useServicesStore((state) => state.refresh);
  const config = useSettingsStore((state) => state.config);
  const sites = useSitesStore((state) => state.view);
  const loadSites = useSitesStore((state) => state.load);

  useEffect(() => {
    ipc.systemInfo().then(setSystem).catch(reportError);
    refreshPackages().catch(reportError);
    refreshServices().catch(reportError);
  }, [refreshPackages, refreshServices]);

  useEffect(() => {
    setSitesError(null);
    loadSites().catch((error) => setSitesError(toIpcError(error)));
  }, [loadSites]);

  const installed = (id: string) =>
    catalog.find((entry) => entry.id === id)?.versions.filter((v) => v.installed) ?? [];
  const nginx = services.find((service) => service.id === 'nginx');
  // The service list is live, the site list is a snapshot: the first one decides when it knows.
  const answering = nginx ? nginx.state === 'running' : (sites?.nginxRunning ?? false);
  const canOpenPma = answering && installed('phpmyadmin').length > 0;
  const ports = config?.ports ?? defaultPorts;
  const suffix = ports.http === 80 ? '' : `:${ports.http}`;
  const openPhpMyAdmin = () =>
    void ipc
      .mysqlGetView()
      .then((mysql) => (mysql.phpmyadminUrl ? ipc.systemOpenUrl(mysql.phpmyadminUrl) : undefined))
      .catch(reportError);

  return (
    <div className={styles.page}>
      <PageHeader
        title={t('dashboard.title')}
        actions={
          <>
            <Button
              disabled={!answering}
              onClick={() => void ipc.systemOpenUrl(`http://localhost${suffix}/`).catch(reportError)}
            >
              <Icon name="browser" size={15} />
              {t('dashboard.openLocalhost')}
            </Button>
            <Button
              disabled={!canOpenPma}
              title={canOpenPma ? undefined : t('dashboard.phpMyAdminNeeds')}
              onClick={openPhpMyAdmin}
            >
              <Icon name="database" size={15} />
              {t('dashboard.openPhpMyAdmin')}
            </Button>
          </>
        }
      />
      {services.length > 0 ? (
        <RequestRoute
          sites={sites?.sites ?? []}
          services={services}
          ports={ports}
          tlds={config?.tlds ?? []}
          defaultPhp={config?.defaultPhp ?? null}
        />
      ) : (
        <Skeleton className={styles.routeSkeleton} />
      )}
      <div className={styles.columns}>
        <div className={styles.column}>
          <SitesSummaryCard view={sites} error={sitesError} answering={answering} />
          <DashboardDoctorCard />
        </div>
        <div className={styles.column}>
          <ServicesSummaryCard services={services} />
          <SystemCard system={system} php={installed('php').map((v) => v.version)} />
        </div>
      </div>
    </div>
  );
}
