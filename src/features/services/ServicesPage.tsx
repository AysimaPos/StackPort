import { useEffect, useState } from 'react';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { CatalogBar } from '../../components/CatalogBar/CatalogBar';
import { EmptyState } from '../../components/EmptyState/EmptyState';
import { PageHeader } from '../../components/PageHeader/PageHeader';
import { t } from '../../i18n';
import { usePackagesStore } from '../../stores/packages';
import { runServiceAction } from '../../stores/serviceActions';
import { useServiceList, useServicesStore } from '../../stores/services';
import { notifyError } from '../../stores/toasts';
import { NewSeriesCard } from './NewSeriesCard';
import { OldVersionsBar } from './OldVersionsBar';
import {
  dismissSeries,
  installVersion,
  removeOldVersions,
  uninstallVersion,
  updateVersion,
} from './packageActions';
import { PackageCard } from './PackageCard';
import { orderPackages } from './packageOrder';
import { ServiceCard } from './ServiceCard';
import styles from './ServicesPage.module.css';
import { UpdatesCard } from './UpdatesCard';

export function ServicesPage() {
  const catalog = usePackagesStore((s) => s.catalog);
  const refresh = usePackagesStore((s) => s.refresh);
  const working = usePackagesStore((s) => s.working);
  // Which of the two bulk actions is in flight. Both buttons drive the whole supervisor, so a
  // second click — on either of them — would race the first one over the same services.
  const [allBusy, setAllBusy] = useState<'start' | 'stop' | null>(null);

  const services = useServiceList();
  const busyMap = useServicesStore((s) => s.busy);
  const refreshServices = useServicesStore((s) => s.refresh);
  const { startAll, stopAll, setAutostart } = useServicesStore.getState();

  useEffect(() => {
    refresh().catch(notifyError);
  }, [refresh]);

  useEffect(() => {
    refreshServices().catch(notifyError);
  }, [refreshServices]);

  const runAll = (which: 'start' | 'stop', action: () => Promise<void>) => async () => {
    if (allBusy) return;
    setAllBusy(which);
    try {
      await action();
    } catch (e) {
      notifyError(e);
    } finally {
      setAllBusy(null);
    }
  };

  return (
    <div className={styles.page}>
      <PageHeader
        title={t('services.title')}
        description={t('services.description')}
        actions={
          <>
            <Button
              onClick={() => void runAll('start', startAll)()}
              disabled={allBusy !== null}
              loading={allBusy === 'start'}
            >
              {t('services.startAll')}
            </Button>
            <Button
              onClick={() => void runAll('stop', stopAll)()}
              disabled={allBusy !== null}
              loading={allBusy === 'stop'}
            >
              {t('services.stopAll')}
            </Button>
          </>
        }
      />
      <div className={styles.news}>
        <UpdatesCard onUpdate={(entry, v) => void updateVersion(entry, v)} />
        <NewSeriesCard
          onInstall={(entry, v) => void installVersion(entry, v)}
          onDismiss={(entry, series) => void dismissSeries(entry, series)}
        />
      </div>
      <Card title={t('services.runtimeTitle')} description={t('services.runtimeDescription')}>
        {services.length === 0 ? <p className={styles.sectionDescription}>{t('services.noRuntimes')}</p> : null}
        <div className={styles.services}>
          {services.map((s) => (
            <ServiceCard
              key={s.id}
              service={s}
              busy={!!busyMap[s.id]}
              onStart={(id) => void runServiceAction(id, 'start')}
              onStop={(id) => void runServiceAction(id, 'stop')}
              onRestart={(id) => void runServiceAction(id, 'restart')}
              onReload={(id) => void runServiceAction(id, 'reload')}
              onAutostart={(id, enabled) => void setAutostart(id, enabled).catch(notifyError)}
            />
          ))}
        </div>
      </Card>
      <section className={styles.packages}>
        <div className={styles.sectionHeader}>
          <div>
            <h2 className={styles.sectionTitle}>{t('services.packagesTitle')}</h2>
            <p className={styles.sectionDescription}>{t('services.packagesDescription')}</p>
          </div>
          <CatalogBar />
        </div>
        <OldVersionsBar onRemove={removeOldVersions} />
        {catalog.length === 0 ? <EmptyState title={t('services.empty')} /> : null}
        <div className={styles.packageList}>
          {orderPackages(catalog).map((entry) => (
            <PackageCard
              key={entry.id}
              entry={entry}
              working={working[entry.id]?.version}
              onInstall={(v) => void installVersion(entry, v)}
              onUpdate={(v) => void updateVersion(entry, v)}
              onUninstall={(v, purge) => void uninstallVersion(entry, v, purge)}
            />
          ))}
        </div>
      </section>
    </div>
  );
}
