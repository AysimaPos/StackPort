import { useCallback, useEffect, useState } from 'react';
import { t } from '../../i18n';
import { toIpcError, type IpcError } from '../../lib/ipc';
import { waitForJob } from '../../stores/jobs';
import { useSitesStore } from '../../stores/sites';
import { reportError, useToasts } from '../../stores/toasts';
import type { DoctorReport, EnvChange, SiteCheck } from '../../types';

/** The check whose fix is running, and whether it turned into a background job. */
interface Fix {
  check: SiteCheck;
  job: boolean;
}

/** State written by a request that can land long after it was sent, keyed by the site id that
 *  asked for it. That key is what makes a late answer harmless: the panel only ever reads the
 *  **open** card's slot, so nothing can be shown under — or posted for — a card that did not ask. */
type ById<T> = Record<string, T>;

function put<T>(map: ById<T>, id: string, value: T | null): ById<T> {
  const next = { ...map };
  if (value === null) delete next[id];
  else next[id] = value;
  return next;
}

export interface SiteDoctor {
  /** The newest pass for the open card, or `null` while none has come back. */
  report: DoctorReport | null;
  /** A doctor pass or a fix of the open card is in flight. */
  busy: boolean;
  error: IpcError | null;
  fixing: Fix | null;
  envChanges: EnvChange[] | null;
  envError: IpcError | null;
  run: () => void;
  fix: (check: SiteCheck) => void;
  preview: () => void;
  apply: () => void;
}

/**
 * Everything the doctor drawer of the open card does, kept out of the page itself.
 *
 * `openId` is the card whose panel is showing (`null` when none is). The doctor runs once, the
 * first time a card is opened; reopening shows what that pass found and `sites.doctorRun` is how
 * the user asks again.
 */
export function useSiteDoctor(openId: string | null): SiteDoctor {
  const report = useSitesStore((s) => (openId === null ? null : (s.reports[openId] ?? null)));
  const { doctor, fix, envPreview, envApply } = useSitesStore.getState();
  const push = useToasts((s) => s.push);
  const [running, setRunning] = useState<ById<true>>({});
  const [errors, setErrors] = useState<ById<IpcError>>({});
  const [fixing, setFixing] = useState<ById<Fix>>({});
  const [previews, setPreviews] = useState<ById<EnvChange[]>>({});
  const [envErrors, setEnvErrors] = useState<ById<IpcError>>({});

  const runDoctor = useCallback(
    async (id: string): Promise<void> => {
      setRunning((m) => put(m, id, true));
      setErrors((m) => put(m, id, null));
      try {
        await doctor(id);
      } catch (e) {
        reportError(e);
        setErrors((m) => put(m, id, toIpcError(e)));
      } finally {
        setRunning((m) => put(m, id, null));
      }
    },
    [doctor],
  );

  useEffect(() => {
    if (openId === null) return;
    if (useSitesStore.getState().reports[openId]) return;
    void runDoctor(openId);
  }, [openId, runDoctor]);

  const runPreview = useCallback(
    async (id: string): Promise<void> => {
      setEnvErrors((m) => put(m, id, null));
      try {
        const rows = await envPreview(id);
        setPreviews((m) => put(m, id, rows));
      } catch (e) {
        reportError(e);
        setPreviews((m) => put(m, id, null));
        setEnvErrors((m) => put(m, id, toIpcError(e)));
      }
    },
    [envPreview],
  );

  const runFix = async (id: string, check: SiteCheck): Promise<void> => {
    // Never two fixes for one site at once. The panel's buttons are disabled while one runs; this
    // is the invariant behind them — a second `composer install` in the same `vendor/`, or a
    // second `key:generate` over the same `.env`, would race the first.
    if (fixing[id]) return;
    setFixing((m) => put(m, id, { check, job: false }));
    try {
      const result = await fix(id, check);
      // Only an inline fix is finished when the command returns. A fix that spawned a job hands
      // back the report from *before* it ran, so the panel waits for the job and asks again.
      if (result.jobId === null) {
        push({ tone: 'ok', title: t('sites.doctorFixed') });
        return;
      }
      setFixing((m) => put(m, id, { check, job: true }));
      await waitForJob(result.jobId)
        .then((job) => {
          if (job.error) reportError(job.error);
        })
        .catch(reportError);
      await runDoctor(id);
    } catch (e) {
      reportError(e);
    } finally {
      setFixing((m) => put(m, id, null));
    }
  };

  const runApply = async (id: string, changes: EnvChange[]): Promise<void> => {
    try {
      // The store files the fresh report `sites_env_apply` returns, so the findings above the
      // helper are already up to date; only the preview has to be taken again.
      await envApply(id, changes);
      push({ tone: 'ok', title: t('sites.envApplied') });
      await runPreview(id);
    } catch (e) {
      reportError(e);
      // `conflict` means the file moved under the preview — the user edited it in their own
      // editor in between — so fresh rows are the only useful answer.
      if (toIpcError(e).kind === 'conflict') await runPreview(id);
      else setEnvErrors((m) => put(m, id, toIpcError(e)));
    }
  };

  const open = openId;
  const current = open === null ? null : (fixing[open] ?? null);
  return {
    report,
    busy: open !== null && (running[open] === true || current !== null),
    error: open === null ? null : (errors[open] ?? null),
    fixing: current,
    envChanges: open === null ? null : (previews[open] ?? null),
    envError: open === null ? null : (envErrors[open] ?? null),
    run: () => (open === null ? undefined : void runDoctor(open)),
    fix: (check) => (open === null ? undefined : void runFix(open, check)),
    preview: () => (open === null ? undefined : void runPreview(open)),
    // Only rows this card previewed can be posted for it: `previews` is keyed by the id that
    // asked, so an answer that arrived for another card is not reachable from here.
    apply: () => {
      const rows = open === null ? undefined : previews[open];
      if (open === null || !rows || rows.length === 0) return;
      void runApply(open, rows);
    },
  };
}
