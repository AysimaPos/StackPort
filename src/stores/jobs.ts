import { create } from 'zustand';
import { t } from '../i18n';
import { ipc, IpcError } from '../lib/ipc';
import { isJobFinished, type JobInfo, type JobUpdate } from '../types';

export interface JobView extends JobUpdate {
  log: string[];
}

interface JobsState {
  jobs: Record<string, JobView>;
  order: string[];
  applyUpdate: (update: JobUpdate) => void;
  refresh: () => Promise<void>;
  cancel: (id: string) => Promise<void>;
}

const fromInfo = (info: JobInfo): JobView => ({ ...info, line: null, log: info.log });

export const useJobsStore = create<JobsState>()((set, get) => ({
  jobs: {},
  order: [],
  applyUpdate: (update) =>
    set((state) => {
      const previous = state.jobs[update.id];
      const log = update.line ? [...(previous?.log ?? []), update.line] : (previous?.log ?? []);
      const order = state.order.includes(update.id) ? state.order : [update.id, ...state.order];
      return { jobs: { ...state.jobs, [update.id]: { ...update, log } }, order };
    }),
  refresh: async () => {
    const list = await ipc.jobsList();
    set({ jobs: Object.fromEntries(list.map((j) => [j.id, fromInfo(j)])), order: list.map((j) => j.id) });
  },
  cancel: async (id) => {
    await ipc.jobsCancel(id);
    void get().refresh();
  },
}));

export const activeJobs = (state: JobsState): JobView[] =>
  state.order.map((id) => state.jobs[id]).filter((j): j is JobView => !!j && !isJobFinished(j.status));

/**
 * How a finished-but-not-succeeded job should be reported. A job that failed carries its own
 * `AppError` and keeps it verbatim; a job the user cancelled carries none, and inventing an
 * `internal` one for it would paint an expected outcome red. Hand the result to `reportError`,
 * which picks the tone from the kind — the same rule `app:error` follows.
 */
export const jobFailure = (job: JobView): IpcError =>
  job.error
    ? new IpcError(job.error)
    : new IpcError({
        kind: job.status === 'cancelled' ? 'cancelled' : 'internal',
        message: job.message ?? job.title,
      });

/**
 * Every pending wait's canceller. A wait arms a half-hour timeout and a store subscription,
 * and nothing outside this module knows they exist — this set is how they can still be cut.
 */
const pendingWaits = new Set<() => void>();

/**
 * Cancels every pending `waitForJob`, rejecting each with kind `cancelled`. The application's
 * root effect calls it in its cleanup: a thirty-minute timeout must not outlive the tree that
 * armed it and then fire into a store nothing is watching any more.
 */
export function cancelJobWaits(): void {
  for (const cancel of [...pendingWaits]) cancel();
}

/**
 * Resolves when the job reaches a finished status (succeeded/failed/cancelled).
 * Rejects after `timeoutMs` (default 30 minutes) if it never does, unsubscribing
 * from the store either way so the subscription never leaks: kind 'timeout' if
 * the job is still present but stuck, kind 'notFound' if the id never showed up.
 * `cancelJobWaits` ends it early with kind 'cancelled'.
 */
export function waitForJob(id: string, timeoutMs = 30 * 60_000): Promise<JobView> {
  return new Promise((resolve, reject) => {
    let unsubscribe: () => void = () => undefined;
    // One exit for every path: the timer, the subscription and the registry entry are dropped
    // together, or a wait that is over still costs a timer.
    const done = () => {
      window.clearTimeout(timer);
      pendingWaits.delete(cancel);
      unsubscribe();
    };
    const cancel = () => {
      done();
      reject(new IpcError({ kind: 'cancelled', message: t('jobs.waitCancelled') }));
    };
    const finish = (state: JobsState): boolean => {
      const job = state.jobs[id];
      if (job && isJobFinished(job.status)) {
        done();
        resolve(job);
        return true;
      }
      return false;
    };
    const timer = window.setTimeout(() => {
      done();
      const stillMissing = !useJobsStore.getState().jobs[id];
      reject(
        stillMissing
          ? new IpcError({ kind: 'notFound', message: t('jobs.notFound') })
          : new IpcError({ kind: 'timeout', message: t('jobs.timedOut') }),
      );
    }, timeoutMs);
    pendingWaits.add(cancel);
    if (finish(useJobsStore.getState())) return;
    unsubscribe = useJobsStore.subscribe((state) => {
      finish(state);
    });
  });
}
