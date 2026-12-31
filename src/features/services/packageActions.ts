import { t } from '../../i18n';
import { displayName } from '../../lib/names';
import { jobFailure, useJobsStore, waitForJob } from '../../stores/jobs';
import { usePackagesStore } from '../../stores/packages';
import { notifyError, reportError, useToasts } from '../../stores/toasts';
import type { CatalogEntry } from '../../types';

/** Follows one install or update job to its end. What is running is kept in the store and not in
 *  the page, so leaving the page neither loses the outcome nor unlocks a second start. */
async function follow(
  entry: CatalogEntry,
  version: string,
  start: () => Promise<string>,
  texts: { started: string; finished: string },
) {
  const { setWorking } = usePackagesStore.getState();
  const { push } = useToasts.getState();
  setWorking(entry.id, { version, jobId: null });
  try {
    const jobId = await start();
    setWorking(entry.id, { version, jobId });
    push({ tone: 'info', title: texts.started });
    void useJobsStore.getState().refresh();
    const result = await waitForJob(jobId);
    // A cancelled job is an expected, user-initiated outcome: `reportError` reads the kind and
    // gives it a notice rather than the red banner a real failure earns.
    if (result.status !== 'succeeded') reportError(jobFailure(result));
    else push({ tone: 'ok', title: texts.finished });
  } catch (e) {
    reportError(e);
  } finally {
    setWorking(entry.id, null);
  }
}

export function installVersion(entry: CatalogEntry, version: string) {
  const name = `${displayName(entry)} ${version}`;
  return follow(entry, version, () => usePackagesStore.getState().install(entry.id, version), {
    started: t('toast.installStarted', { name }),
    finished: t('toast.installFinished', { name }),
  });
}

export function updateVersion(entry: CatalogEntry, version: string) {
  const name = `${displayName(entry)} ${version}`;
  return follow(entry, version, () => usePackagesStore.getState().update(entry.id, version), {
    started: t('toast.updateStarted', { name }),
    finished: t('toast.updateFinished', { name }),
  });
}

export async function uninstallVersion(entry: CatalogEntry, version: string, purge: boolean) {
  try {
    await usePackagesStore.getState().uninstall(entry.id, version, purge);
    useToasts
      .getState()
      .push({ tone: 'ok', title: t('toast.uninstalled', { name: `${displayName(entry)} ${version}` }) });
  } catch (e) {
    notifyError(e);
  }
}

export async function removeOldVersions() {
  try {
    await usePackagesStore.getState().removeReplaced();
    useToasts.getState().push({ tone: 'ok', title: t('toast.oldVersionsRemoved') });
  } catch (e) {
    notifyError(e);
  }
}

export async function dismissSeries(entry: CatalogEntry, series: string) {
  try {
    await usePackagesStore.getState().dismissSeries(entry.id, series);
  } catch (e) {
    notifyError(e);
  }
}
