import { create } from 'zustand';
import { ipc } from '../lib/ipc';
import type { CatalogEntry, CatalogInfo, CatalogRefresh, CatalogVersion } from '../types';

/** The version of one package that is being installed or updated, and the job doing it. */
interface Working {
  version: string;
  jobId: string | null;
}

interface PackagesState {
  catalog: CatalogEntry[];
  /** By package id. One entry per package, because the backend takes one install per package. */
  working: Record<string, Working>;
  loading: boolean;
  /** Where the active catalog came from; `null` until the first `refreshInfo`. */
  info: CatalogInfo | null;
  refreshing: boolean;
  refresh: () => Promise<void>;
  refreshInfo: () => Promise<void>;
  refreshCatalog: () => Promise<CatalogRefresh>;
  setWorking: (id: string, working: Working | null) => void;
  install: (id: string, version: string) => Promise<string>;
  update: (id: string, version: string) => Promise<string>;
  uninstall: (id: string, version: string, purgeData: boolean) => Promise<void>;
  removeReplaced: () => Promise<void>;
  dismissSeries: (id: string, series: string) => Promise<void>;
}

export const usePackagesStore = create<PackagesState>()((set, get) => ({
  catalog: [],
  working: {},
  loading: false,
  info: null,
  refreshing: false,
  refresh: async () => {
    set({ loading: true });
    try {
      set({ catalog: (await ipc.packagesCatalog()) ?? [] });
    } finally {
      set({ loading: false });
    }
  },
  refreshInfo: async () => {
    set({ info: (await ipc.packagesCatalogInfo()) ?? null });
  },
  refreshCatalog: async () => {
    set({ refreshing: true });
    try {
      const result = await ipc.packagesRefreshCatalog();
      set({ info: result });
      await get().refresh();
      return result;
    } finally {
      set({ refreshing: false });
    }
  },
  setWorking: (id, working) =>
    set((s) => {
      const next = { ...s.working };
      if (working) next[id] = working;
      else delete next[id];
      return { working: next };
    }),
  install: (id, version) => ipc.packagesInstall(id, version),
  update: (id, version) => ipc.packagesUpdate(id, version),
  uninstall: async (id, version, purgeData) => {
    await ipc.packagesUninstall(id, version, purgeData);
    await get().refresh();
  },
  removeReplaced: async () => {
    try {
      await ipc.packagesRemoveReplaced();
    } finally {
      // One that was refused does not keep the others, so some may be gone either way.
      await get().refresh();
    }
  },
  dismissSeries: async (id, series) => {
    await ipc.packagesDismissSeries(id, series);
    await get().refresh();
  },
}));

/** Whether installing it would change anything: a newer installed version would still be used. */
export const isUsable = (v: CatalogVersion) => v.installed || v.replacedBy === null;

export const defaultVersionOf = (entry: CatalogEntry) => {
  const usable = entry.versions.filter(isUsable);
  return usable.find((v) => v.isDefault) ?? usable[0] ?? null;
};

/** What the Services page has to tell: updates and new series. */
export const newsCount = (catalog: CatalogEntry[]) =>
  catalog.reduce((count, entry) => count + entry.updates.length + entry.newSeries.length, 0);

export interface OldVersion {
  entry: CatalogEntry;
  version: string;
  bytes: number;
}

/** The installed versions a newer one took the place of. */
export const oldVersions = (catalog: CatalogEntry[]): OldVersion[] =>
  catalog.flatMap((entry) =>
    entry.versions
      .filter((v) => v.installed && v.replacedBy !== null)
      .map((v) => ({ entry, version: v.version, bytes: v.bytes ?? 0 })),
  );
