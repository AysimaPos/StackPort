import { create } from 'zustand';
import { t } from '../i18n';
import { ipc } from '../lib/ipc';
import type { CatalogEntry, FpmPoolSettings, PhpConfigView, PhpIniSettings, PhpSaveResult } from '../types';

/** "major.minor" as a fixed-length tuple so destructuring stays `number`, not `number | undefined`
 *  (the project builds with `noUncheckedIndexedAccess`, which taints plain array destructuring). */
function seriesParts(series: string): [number, number] {
  const parts = series.split('.');
  return [Number(parts[0] ?? 0), Number(parts[1] ?? 0)];
}

/** Installed PHP series from the package catalog, newest first ("8.4" before "8.3"). */
export function installedPhpSeries(catalog: CatalogEntry[]): string[] {
  const php = catalog.find((entry) => entry.id === 'php');
  const series = new Set<string>();
  for (const v of php?.versions ?? []) if (v.installed && v.series) series.add(v.series);
  return Array.from(series).sort((a, b) => {
    const [am, an] = seriesParts(a);
    const [bm, bn] = seriesParts(b);
    return bm - am || bn - an;
  });
}

interface PhpConfigState {
  series: string[];
  selected: string | null;
  view: PhpConfigView | null;
  loading: boolean;
  saving: boolean;
  loadSeries: () => Promise<void>;
  select: (series: string) => Promise<void>;
  saveSettings: (settings: PhpIniSettings) => Promise<PhpSaveResult>;
  saveIni: (text: string) => Promise<PhpSaveResult>;
  savePool: (pool: FpmPoolSettings) => Promise<PhpSaveResult>;
  resetIni: () => Promise<PhpSaveResult>;
}

export const usePhpConfigStore = create<PhpConfigState>()((set, get) => {
  const save = async (run: (series: string) => Promise<PhpSaveResult>): Promise<PhpSaveResult> => {
    const series = get().selected;
    if (!series) throw new Error(t('php.noneSelected'));
    set({ saving: true });
    try {
      const result = await run(series);
      set({ view: result.view });
      return result;
    } finally {
      set({ saving: false });
    }
  };
  return {
    series: [],
    selected: null,
    view: null,
    loading: false,
    saving: false,
    loadSeries: async () => {
      set({ loading: true });
      try {
        const series = installedPhpSeries(await ipc.packagesCatalog());
        const selected = get().selected && series.includes(get().selected as string) ? get().selected : (series[0] ?? null);
        set({ series, selected });
        if (selected) set({ view: await ipc.phpGetConfig(selected) });
        else set({ view: null });
      } finally {
        set({ loading: false });
      }
    },
    select: async (series) => {
      // `selected` drives the tab strip and is the series every save is addressed to, so a
      // failed load must put it back: otherwise the tabs show 8.3 while the forms still hold
      // 8.4's file, and a later raw save would write 8.4's text into 8.3's php.ini.
      const previous = get().selected;
      set({ selected: series, loading: true });
      try {
        set({ view: await ipc.phpGetConfig(series) });
      } catch (e) {
        set({ selected: previous });
        throw e;
      } finally {
        set({ loading: false });
      }
    },
    saveSettings: (settings) => save((s) => ipc.phpSaveSettings(s, settings)),
    saveIni: (text) => save((s) => ipc.phpSaveIni(s, text)),
    savePool: (pool) => save((s) => ipc.phpSavePool(s, pool)),
    resetIni: () => save((s) => ipc.phpResetIni(s)),
  };
});
