import { create } from 'zustand';
import { setLanguage, t } from '../i18n';
import { onUninstallStep } from '../lib/events';
import { ipc, IpcError } from '../lib/ipc';
import { waitForJob, type JobView } from './jobs';
import { useSetupStore } from './setup';
import type {
  AppConfig,
  ConfigPatch,
  Consequence,
  PendingConsequence,
  SettingsSaveResult,
  SettingsView,
  StepResult,
  UninstallOptions,
  UninstallStep,
} from '../types';

/**
 * The uninstall that is running right now. It lives here, not in the dialog, because the run
 * outlives the dialog: the `uninstall:step` subscription is installed when the run starts and
 * torn down when the job ends, so a dialog that is closed mid-run hides the checklist without
 * losing a single step — and cannot arm a second one.
 */
export interface UninstallRun {
  /** `null` for the moment between subscribing and `settings_uninstall` answering. */
  jobId: string | null;
  /** The job has ended: nothing more will arrive. */
  finished: boolean;
  /** A step failed, the run reported nothing at all, or the job itself did not end in
   *  `succeeded` (cancelled, or the wait timed out) — none of those is a finished uninstall. */
  failed: boolean;
}

interface SettingsState {
  /** The plain configuration, as `settings_get` answers it (the root password is redacted).
   *  Read app-wide — the theme, the language and the HTTP port all come from here. */
  config: AppConfig | null;
  /** Everything the Settings page needs; `null` until that page asks for it. */
  view: SettingsView | null;
  saving: boolean;
  /** What the last save could not carry out — a declined password dialog lands here too. */
  pending: PendingConsequence[];
  /** The live uninstall checklist, fed by the `uninstall:step` event; one entry per step id,
   *  in arrival order. Recorded only while `uninstallRun` is set. */
  uninstallResults: StepResult[];
  /** The run those results belong to, or `null` when nothing is running or waiting to be read. */
  uninstallRun: UninstallRun | null;
  load: () => Promise<void>;
  loadView: () => Promise<void>;
  preview: (patch: ConfigPatch) => Promise<Consequence[]>;
  update: (patch: ConfigPatch) => Promise<SettingsSaveResult>;
  setLoginItem: (enabled: boolean) => Promise<void>;
  setPathIntegration: (enabled: boolean) => Promise<void>;
  rerunSetup: () => Promise<void>;
  uninstallPlan: (options: UninstallOptions) => Promise<UninstallStep[]>;
  uninstall: (options: UninstallOptions) => Promise<string>;
  applyUninstallStep: (step: StepResult) => void;
  /** Forget a **finished** run, so the dialog starts from a fresh plan next time. A run that is
   *  still in flight is never forgotten: the call is a no-op. */
  dismissUninstallRun: () => void;
  /** Drop the last save's unfinished half. The Settings page calls this as it mounts, because
   *  the "Uygulanan adımlar" card `pending` belongs with is local state that dies with the
   *  mount — and a reload cannot do it: `settings_update` emits `settings:changed` before it
   *  answers, so the reload that event triggers can land *after* the save that filled it. */
  clearPending: () => void;
}

export const useSettingsStore = create<SettingsState>()((set, get) => {
  // Shared by every mutating action (the `stores/dns.ts` shape): `saving` is cleared in
  // `finally`, and nothing is replaced until the call actually resolves — so a rejection,
  // including a declined admin prompt, leaves the last known-good state on screen.
  const mutate = async <T>(run: () => Promise<T>): Promise<T> => {
    set({ saving: true });
    try {
      return await run();
    } finally {
      set({ saving: false });
    }
  };
  // `config` is kept in step with every view the backend hands back: three files outside the
  // Settings page read it and must not go stale after a save.
  const applyView = (run: () => Promise<SettingsView>): Promise<void> =>
    mutate(async () => {
      const view = await run();
      set({ view, config: view.config });
    });
  return {
    config: null,
    view: null,
    saving: false,
    pending: [],
    uninstallResults: [],
    uninstallRun: null,
    load: async () => set({ config: await ipc.settingsGet() }),
    loadView: async () => {
      const view = await ipc.settingsView();
      set({ view, config: view.config });
    },
    preview: (patch) => ipc.settingsPreview(patch),
    update: (patch) =>
      mutate(async () => {
        const result = await ipc.settingsUpdate(patch);
        set({ view: result.view, config: result.view.config, pending: result.pending });
        return result;
      }),
    setLoginItem: (enabled) => applyView(() => ipc.settingsSetLoginItem(enabled)),
    setPathIntegration: (enabled) => applyView(() => ipc.settingsSetPathIntegration(enabled)),
    rerunSetup: () =>
      mutate(async () => {
        // The wizard is driven by the setup store, so the answer goes straight there instead of
        // waiting for the `settings:changed` round trip App.tsx also listens to.
        useSetupStore.setState({ info: await ipc.settingsRerunSetup() });
      }),
    // Read-only, like `preview`: it shows what an uninstall *would* do, so it does not raise
    // `saving` and cannot disable the page's own Save button while the dialog is open.
    uninstallPlan: (options) => ipc.settingsUninstallPlan(options),
    uninstall: async (options) => {
      const current = get().uninstallRun;
      // The same refusal the backend's single-flight guard gives, so both doors read alike.
      if (current && !current.finished)
        throw new IpcError({
          kind: 'conflict',
          message: t('settings.uninstallBusy'),
          hint: t('settings.uninstallBusyHint'),
        });
      // Subscribed — and registered — before the job exists: `run_all` can emit its refusal
      // result in the same tick it starts, and a step emitted before the listener is up is gone
      // for good. `saving` covers the whole run, not just the call that hands back the id.
      set({
        saving: true,
        uninstallResults: [],
        uninstallRun: { jobId: null, finished: false, failed: false },
      });
      const unlisten = await onUninstallStep((step) => get().applyUninstallStep(step));
      try {
        const jobId = await ipc.settingsUninstall(options);
        set((s) => ({ uninstallRun: s.uninstallRun ? { ...s.uninstallRun, jobId } : null }));
        // Whatever ends the job ends the run — including the timeout `waitForJob` rejects with,
        // which is the end of everything this store can say about it. The job's own status is
        // part of the verdict: three steps done and a fourth that hung, or a job that was
        // cancelled, is not an uninstall that finished.
        const end = (job?: JobView) => {
          unlisten();
          set((s) => ({
            saving: false,
            uninstallRun: s.uninstallRun
              ? {
                  ...s.uninstallRun,
                  finished: true,
                  failed:
                    s.uninstallResults.length === 0 ||
                    s.uninstallResults.some((r) => r.status === 'failed') ||
                    job?.status !== 'succeeded',
                }
              : null,
          }));
        };
        void waitForJob(jobId).then(
          (job) => end(job),
          () => end(),
        );
        return jobId;
      } catch (e) {
        unlisten();
        set({ saving: false, uninstallRun: null });
        throw e;
      }
    },
    applyUninstallStep: (step) =>
      set((s) => {
        // No run behind it: a late event from one that was already dismissed.
        if (!s.uninstallRun) return {};
        const at = s.uninstallResults.findIndex((r) => r.id === step.id);
        if (at === -1) return { uninstallResults: [...s.uninstallResults, step] };
        const next = [...s.uninstallResults];
        next[at] = step;
        return { uninstallResults: next };
      }),
    clearPending: () => set({ pending: [] }),
    dismissUninstallRun: () =>
      set((s) =>
        // Nulling a live run would leave its listener recording into nothing: every step still to
        // come would be dropped and the start button would re-arm behind the backend's guard.
        s.uninstallRun && !s.uninstallRun.finished ? {} : { uninstallRun: null, uninstallResults: [] },
      ),
  };
});

// At once, not with the next render: the toast that reports the save is worded before that.
useSettingsStore.subscribe(({ config }) => {
  if (config) setLanguage(config.language);
});
