import { useCallback, useEffect, useState } from 'react';
import { useNavigate, useSearchParams } from 'react-router';
import { Button } from '../../components/Button/Button';
import { EmptyState } from '../../components/EmptyState/EmptyState';
import { PageHeader } from '../../components/PageHeader/PageHeader';
import { ValidationOutput } from '../../components/ValidationOutput/ValidationOutput';
import { t } from '../../i18n';
import { onSitesChanged } from '../../lib/events';
import { ipc, toIpcError, type IpcError } from '../../lib/ipc';
import { askUser } from '../../stores/confirm';
import { useLogsStore } from '../../stores/logs';
import { useSitesStore } from '../../stores/sites';
import { reportError, useToasts } from '../../stores/toasts';
import type { DoctorReport, SiteCheck, SiteForm, SiteView } from '../../types';
import { DoctorPanel } from './DoctorPanel';
import { EnvHelperCard } from './EnvHelperCard';
import { SiteCard } from './SiteCard';
import { SiteFormCard } from './SiteFormCard';
import styles from './SitesPage.module.css';
import { useSiteDoctor } from './useSiteDoctor';

/** Findings that mean there is no `.env` to edit: it is missing, unreadable, or written in a way
 *  Laravel itself would refuse. Rewriting a file in any of those states would be guesswork. */
const ENV_BLOCKERS: readonly SiteCheck[] = ['env', 'envUnreadable', 'envInvalid'];

function offersEnvHelper(view: SiteView, report: DoctorReport | null): boolean {
  if (view.site.kind !== 'laravel' || report === null) return false;
  return !report.findings.some((f) => ENV_BLOCKERS.includes(f.check));
}

/** Whether the list now holds what was just submitted. `path` is left out on purpose: the backend
 *  stores it canonicalised, so comparing it would report a landed save as a lost one. */
function landed(sites: SiteView[], form: SiteForm, target: SiteView | null): boolean {
  const found = sites.find((s) => s.site.domain === form.domain);
  if (!found) return false;
  if (!target) return true;
  const s = found.site;
  return (
    s.id === target.site.id &&
    s.name === form.name &&
    s.publicPath === form.publicPath &&
    s.kind === form.kind &&
    s.php === form.php &&
    s.ssl === form.ssl &&
    s.forceHttps === form.forceHttps &&
    s.maxBodySize === form.maxBodySize &&
    s.aliases.join(',') === form.aliases.join(',')
  );
}

export function SitesPage() {
  const view = useSitesStore((s) => s.view);
  const saving = useSitesStore((s) => s.saving);
  const { load, add, update, remove } = useSitesStore.getState();
  const push = useToasts((s) => s.push);
  const navigate = useNavigate();
  const [params, setParams] = useSearchParams();
  const [loadError, setLoadError] = useState<IpcError | null>(null);
  /** The add/edit form, or `null` while the list is showing. `site` is `null` for a new site. */
  const [editing, setEditing] = useState<{ site: SiteView | null } | null>(null);
  /** Which card's doctor panel is open, and what that panel is currently doing. */
  const [openDoctorId, setOpenDoctorId] = useState<string | null>(null);
  const doctor = useSiteDoctor(openDoctorId);

  // A list left standing over an unreadable `sites.json` is stale. Opening the site, Finder and
  // Terminal read nothing from the list itself (Terminal resolves the site id on the backend,
  // which answers with the same load error if it still can't read the file), so those stay usable.
  // Logs and the doctor both need a fresh `sites.json` read to resolve the site, so they are out
  // of reach exactly like Edit and Remove until the file is readable again — a save or a removal
  // computed from a stale list would be written against a file the backend cannot load either.
  const stale = loadError !== null;

  const reload = useCallback((): Promise<void> => {
    setLoadError(null);
    return load().catch((e) => setLoadError(toIpcError(e)));
  }, [load]);

  useEffect(() => {
    void reload();
  }, [reload]);

  // Every mutation — this page's own, another window's, or the backend's own repair — announces
  // itself with `sites:changed`; a fresh `sites_list` is the only way to see what it did.
  useEffect(() => {
    const un = onSitesChanged(() => void reload());
    return () => void un.then((f) => f());
  }, [reload]);

  const run = (action: Promise<unknown>) => void action.catch(reportError);

  const openLogs = (site: SiteView) => {
    const { loadSources, select } = useLogsStore.getState();
    run(
      loadSources()
        .then(() => select(site.errorLogId))
        .then(() => navigate('/logs')),
    );
  };

  const removeSite = async (site: SiteView) => {
    if (stale) return push({ tone: 'warn', title: t('sites.removeBlocked') });
    const domain = site.site.domain;
    const agreed = await askUser({
      title: t('sites.removeConfirm', { domain }),
      body: t('sites.removeConfirmBody'),
      action: t('sites.remove'),
      danger: true,
    });
    if (!agreed) return;
    run(remove(site.site.id).then(() => push({ tone: 'ok', title: t('sites.removed', { domain }) })));
  };

  const submit = async (form: SiteForm): Promise<void> => {
    // The list on screen is stale: `sites.json` could not be re-read. Writing it back would be
    // computed from a file the backend is about to refuse anyway, so the save stops here — saying
    // that the *save* was refused, not repeating the read error already shown above the form —
    // and with everything the user typed still in place.
    if (stale) return push({ tone: 'warn', title: t('sites.saveBlocked') });
    const target = editing?.site ?? null;
    try {
      const result = target ? await update(target.site.id, form) : await add(form);
      const domain = result.site.site.domain;
      push({ tone: 'ok', title: t(target ? 'sites.updated' : 'sites.added', { domain }) });
      push(
        result.nginxReloaded
          ? { tone: 'ok', title: t('sites.nginxReloaded') }
          : { tone: 'warn', title: t('sites.nginxNotReloaded') },
      );
      const issues = result.report.findings.filter(
        (f) => f.severity === 'warn' || f.severity === 'error',
      ).length;
      push(
        issues > 0
          ? { tone: 'warn', title: t('sites.reportIssues', { count: issues }) }
          : { tone: 'ok', title: t('sites.reportClean') },
      );
      setEditing(null);
    } catch (e) {
      reportError(e);
      // The save can fail *after* sites.json was written (rendering and reloading nginx are the
      // last steps). Re-read the list once: if the site is on it exactly as submitted, keeping
      // the form open would only claim a failure that did not happen.
      await reload();
      if (landed(useSitesStore.getState().view?.sites ?? [], form, target)) setEditing(null);
    }
  };

  const canAdd = view !== null && !stale;

  // The setup wizard's "İlk siteni ekle" lands here as `#/sites?add=1`; the form is local state,
  // so the hash alone would open nothing. The parameter is dropped as the form opens, so a
  // reload or a later navigation never re-opens it, and `canAdd` is what keeps an unreadable
  // sites.json from opening a form the page has already disabled.
  useEffect(() => {
    if (params.get('add') !== '1' || !canAdd) return;
    setEditing({ site: null });
    setParams({}, { replace: true });
  }, [params, canAdd, setParams]);

  const showEmpty = canAdd && editing === null && view.sites.length === 0;
  const addButton = (
    <Button variant="primary" disabled={!canAdd} onClick={() => setEditing({ site: null })}>
      {t('sites.add')}
    </Button>
  );

  return (
    <div className={styles.page}>
      <PageHeader
        title={t('sites.title')}
        description={t('sites.description')}
        actions={editing !== null || showEmpty ? undefined : addButton}
      />
      {loadError ? (
        <>
          <ValidationOutput
            title={t('common.loadFailed')}
            message={loadError.message}
            hint={loadError.hint}
            details={loadError.details}
          />
          <div className={styles.retry}>
            <Button onClick={() => void reload()}>{t('common.retry')}</Button>
          </div>
        </>
      ) : null}
      {view === null ? (
        loadError ? null : (
          <p className={styles.hint}>{t('common.loading')}</p>
        )
      ) : (
        <>
          {view.nginxInstalled && view.nginxRunning ? null : (
            <ValidationOutput tone="info" title={t('sites.needsNginx')} />
          )}
          {editing !== null ? (
            <SiteFormCard
              view={view}
              initial={editing.site}
              saving={saving}
              blocked={stale}
              onSubmit={submit}
              onCancel={() => setEditing(null)}
            />
          ) : showEmpty ? (
            <EmptyState title={t('sites.empty')} body={t('sites.emptyBody')} action={addButton} />
          ) : (
            <ul className={styles.list}>
              {view.sites.map((site) => (
                <li key={site.site.id} className={styles.site}>
                  <SiteCard
                    view={site}
                    busy={saving || stale}
                    nginxRunning={view.nginxRunning}
                    doctorOpen={openDoctorId === site.site.id}
                    onOpen={() => run(ipc.systemOpenUrl(site.url))}
                    onReveal={() => run(ipc.systemReveal(site.site.path))}
                    onTerminal={() => run(ipc.systemOpenTerminal(site.site.id))}
                    onLogs={() => openLogs(site)}
                    onDoctor={(id) => setOpenDoctorId((open) => (open === id ? null : id))}
                    onEdit={() => (stale ? undefined : setEditing({ site }))}
                    onRemove={() => void removeSite(site)}
                  />
                  {openDoctorId === site.site.id ? (
                    <div className={styles.drawer}>
                      <DoctorPanel
                        view={site}
                        report={doctor.report}
                        busy={doctor.busy || saving}
                        error={doctor.error}
                        fixing={doctor.fixing}
                        onRun={doctor.run}
                        onFix={doctor.fix}
                        onClose={() => setOpenDoctorId(null)}
                      />
                      {offersEnvHelper(site, doctor.report) ? (
                        <EnvHelperCard
                          siteId={site.site.id}
                          changes={doctor.envChanges}
                          busy={saving}
                          error={doctor.envError}
                          onPreview={doctor.preview}
                          onApply={doctor.apply}
                        />
                      ) : null}
                    </div>
                  ) : null}
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </div>
  );
}
