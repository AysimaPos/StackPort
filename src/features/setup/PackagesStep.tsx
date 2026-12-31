import { useEffect, useState } from 'react';
import { Button } from '../../components/Button/Button';
import { CatalogBar } from '../../components/CatalogBar/CatalogBar';
import { ProgressBar } from '../../components/ProgressBar/ProgressBar';
import { t } from '../../i18n';
import { displayName } from '../../lib/names';
import { defaultVersionOf, isUsable, usePackagesStore } from '../../stores/packages';
import { jobFailure, useJobsStore, waitForJob } from '../../stores/jobs';
import { notifyError, reportError } from '../../stores/toasts';
import styles from './SetupWizard.module.css';

export function PackagesStep({ onNext, onBack }: { onNext: () => void; onBack?: () => void }) {
  const catalog = usePackagesStore((s) => s.catalog);
  const refresh = usePackagesStore((s) => s.refresh);
  const install = usePackagesStore((s) => s.install);
  const refreshCatalog = usePackagesStore((s) => s.refreshCatalog);
  const refreshingCatalog = usePackagesStore((s) => s.refreshing);
  const jobs = useJobsStore((s) => s.jobs);
  const [selected, setSelected] = useState<Record<string, boolean>>({});
  const [chosen, setChosen] = useState<Record<string, string>>({});
  const [jobByPackage, setJobByPackage] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    refresh().catch(notifyError);
    // A first installation starts from today's list and not from the one the app was built with.
    // Nobody asked for this, so a failure is silent: the bar above the list says which one it is.
    refreshCatalog().catch(() => undefined);
  }, [refresh, refreshCatalog]);
  useEffect(() => {
    setSelected((prev) => {
      const next = { ...prev };
      for (const entry of catalog)
        // Preselecting is for what is missing: a package that is there in an older version works,
        // and moving it to a newer one is the user's decision.
        if (!(entry.id in next)) next[entry.id] = !entry.versions.some((v) => v.installed);
      return next;
    });
  }, [catalog]);

  const versionOf = (entry: (typeof catalog)[number]) =>
    entry.versions.find((v) => v.version === chosen[entry.id]) ?? defaultVersionOf(entry);

  const chooseVersion = (entry: (typeof catalog)[number], version: string) => {
    setChosen((c) => ({ ...c, [entry.id]: version }));
    const picked = entry.versions.find((v) => v.version === version);
    // A fresh pick means "install this one" — ticking it too saves a click after switching away
    // from an installed default.
    if (picked && !picked.installed) setSelected((s) => ({ ...s, [entry.id]: true }));
  };

  const runInstalls = async () => {
    setBusy(true);
    try {
      for (const entry of catalog) {
        const version = versionOf(entry);
        if (!selected[entry.id] || !version || version.installed) continue;
        const jobId = await install(entry.id, version.version);
        setJobByPackage((m) => ({ ...m, [entry.id]: jobId }));
        const result = await waitForJob(jobId);
        if (result.status !== 'succeeded') throw jobFailure(result);
      }
      await refresh();
      onNext();
    } catch (e) {
      // The kind decides the tone: a cancelled install is a notice, a checksum mismatch is not.
      reportError(e);
      // Whatever did get installed has to show up as installed, or the retry would ask for it
      // again and stop at "already installed".
      await refresh().catch(notifyError);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div>
      <h1 className={styles.title}>{t('setup.packagesTitle')}</h1>
      <p className={styles.description}>{t('setup.packagesDescription')}</p>
      <div className={styles.catalog}>
        <CatalogBar disabled={busy} />
      </div>
      <ul className={styles.list}>
        {catalog.map((entry) => {
          const version = versionOf(entry);
          const installed = entry.versions.filter((v) => v.installed).map((v) => v.version);
          const job = jobByPackage[entry.id] ? jobs[jobByPackage[entry.id] ?? ''] : undefined;
          return (
            <li key={entry.id} className={styles.option}>
              <input
                type="checkbox"
                id={`pkg-${entry.id}`}
                checked={!!selected[entry.id]}
                disabled={busy || !!version?.installed}
                onChange={(e) => setSelected((s) => ({ ...s, [entry.id]: e.target.checked }))}
              />
              <label htmlFor={`pkg-${entry.id}`} className={styles.optionText}>
                <div className={styles.optionName}>
                  {displayName(entry)} {version?.version ?? ''}
                </div>
                <div className={styles.optionMeta}>
                  {version?.installed
                    ? t('common.installed')
                    : (job?.message ??
                      (installed.length > 0
                        ? t('setup.installedVersion', { version: installed.join(', ') })
                        : ''))}
                </div>
                {job && job.status === 'running' ? (
                  <ProgressBar value={job.progress} label={displayName(entry)} />
                ) : null}
              </label>
              {entry.versions.length > 1 ? (
                <select
                  className={styles.optionSelect}
                  aria-label={t('setup.versionFor', { name: displayName(entry) })}
                  value={version?.version ?? ''}
                  disabled={busy}
                  onChange={(e) => chooseVersion(entry, e.target.value)}
                >
                  {entry.versions.map((v) => (
                    <option key={v.version} value={v.version} disabled={!isUsable(v)}>
                      {v.version}
                      {v.installed
                        ? ` (${t('common.installed')})`
                        : v.isDefault
                          ? ` (${t('common.default')})`
                          : ''}
                    </option>
                  ))}
                </select>
              ) : null}
            </li>
          );
        })}
      </ul>
      <div className={styles.actions}>
        {onBack ? (
          <Button className={styles.back} variant="ghost" disabled={busy} onClick={onBack}>
            {t('common.back')}
          </Button>
        ) : null}
        <Button variant="ghost" disabled={busy} onClick={onNext}>
          {t('common.skip')}
        </Button>
        <Button
          variant="primary"
          loading={busy}
          disabled={refreshingCatalog}
          onClick={() => void runInstalls()}
        >
          {busy ? t('setup.installing') : t('setup.installSelected')}
        </Button>
      </div>
    </div>
  );
}
