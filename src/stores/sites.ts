import { create } from 'zustand';
import { ipc } from '../lib/ipc';
import type {
  Detection,
  DoctorReport,
  EnvChange,
  FixResult,
  SaveResult,
  SiteCheck,
  SiteForm,
  SitesView,
} from '../types';

interface SitesState {
  view: SitesView | null;
  loading: boolean;
  saving: boolean;
  /** The newest doctor report per site id. */
  reports: Record<string, DoctorReport>;
  load: () => Promise<void>;
  pickFolder: () => Promise<string | null>;
  detect: (path: string) => Promise<Detection>;
  add: (form: SiteForm) => Promise<SaveResult>;
  update: (id: string, form: SiteForm) => Promise<SaveResult>;
  remove: (id: string) => Promise<void>;
  doctor: (id: string) => Promise<DoctorReport>;
  fix: (id: string, check: SiteCheck) => Promise<FixResult>;
  envPreview: (id: string) => Promise<EnvChange[]>;
  envApply: (id: string, changes: EnvChange[]) => Promise<DoctorReport>;
}

export const useSitesStore = create<SitesState>()((set, get) => {
  const storeReport = (report: DoctorReport): void => {
    set((s) => ({ reports: { ...s.reports, [report.siteId]: report } }));
  };
  // Shared by add/update/fix/envApply: `saving` brackets the call and the freshly returned report
  // is filed under its own site id only once the command actually succeeded — a rejected command
  // leaves both `view` and `reports` exactly as they were. The command's own result (`SaveResult`,
  // `FixResult` or a bare `DoctorReport`) never carries the whole `SitesView`, so `load()` runs
  // once more afterwards to bring `view` back in sync. That refresh is best effort: the change IS
  // saved by then, so a refresh that fails must not turn the success into a failure — the stale
  // list stays until the page's own reload (driven by `sites:changed`) replaces or reports it.
  const mutate = async <T>(run: () => Promise<T>, after: (result: T) => void): Promise<T> => {
    set({ saving: true });
    try {
      const result = await run();
      after(result);
      await get()
        .load()
        .catch(() => undefined);
      return result;
    } finally {
      set({ saving: false });
    }
  };
  return {
    view: null,
    loading: false,
    saving: false,
    reports: {},
    load: async () => {
      set({ loading: true });
      try {
        set({ view: await ipc.sitesList() });
      } finally {
        set({ loading: false });
      }
    },
    pickFolder: () => ipc.sitesPickFolder(),
    detect: (path) => ipc.sitesDetect(path),
    add: (form) => mutate(() => ipc.sitesAdd(form), (result) => storeReport(result.report)),
    update: (id, form) => mutate(() => ipc.sitesUpdate(id, form), (result) => storeReport(result.report)),
    // `sites_remove` already returns the up-to-date `SitesView` itself, so there is no follow-up
    // `load()` to run — unlike the other mutations above, whose results do not carry the list.
    remove: async (id) => {
      set({ saving: true });
      try {
        const view = await ipc.sitesRemove(id);
        set((s) => {
          const reports = { ...s.reports };
          delete reports[id];
          return { view, reports };
        });
      } finally {
        set({ saving: false });
      }
    },
    // A read, not a mutation: no `saving`, no `load()` afterwards.
    doctor: async (id) => {
      const report = await ipc.sitesDoctor(id);
      storeReport(report);
      return report;
    },
    fix: (id, check) => mutate(() => ipc.sitesDoctorFix(id, check), (result) => storeReport(result.report)),
    envPreview: (id) => ipc.sitesEnvPreview(id),
    envApply: (id, changes) => mutate(() => ipc.sitesEnvApply(id, changes), (report) => storeReport(report)),
  };
});
