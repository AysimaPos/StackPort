import { create } from 'zustand';
import { ipc } from '../lib/ipc';
import type { DatabaseInfo, MysqlSaveResult, MysqlSettings, MysqlView } from '../types';

interface MysqlConfigState {
  view: MysqlView | null;
  saving: boolean;
  load: () => Promise<void>;
  saveSettings: (settings: MysqlSettings) => Promise<MysqlSaveResult>;
  saveCnf: (text: string) => Promise<MysqlSaveResult>;
  changePassword: (current: string, next: string) => Promise<void>;
  resetPassword: (next: string) => Promise<void>;
  createDatabase: (name: string) => Promise<void>;
  dropDatabase: (name: string) => Promise<void>;
  refreshDatabases: () => Promise<void>;
}

export const useMysqlConfigStore = create<MysqlConfigState>()((set, get) => {
  const save = async (run: () => Promise<MysqlSaveResult>): Promise<MysqlSaveResult> => {
    set({ saving: true });
    try {
      const result = await run();
      set({ view: result.view });
      return result;
    } finally {
      set({ saving: false });
    }
  };
  // changePassword/resetPassword return the whole MysqlView directly (not wrapped in a
  // save-result), so they replace `view` themselves instead of reading `result.view`.
  const applyView = async (run: () => Promise<MysqlView>): Promise<void> => {
    set({ saving: true });
    try {
      set({ view: await run() });
    } finally {
      set({ saving: false });
    }
  };
  // create/drop/refresh return the full updated database list; splice it into the current
  // view so the rest of the view (settings, connection, cnf…) is left untouched.
  const applyDatabases = async (run: () => Promise<DatabaseInfo[]>): Promise<void> => {
    set({ saving: true });
    try {
      const databases = await run();
      const view = get().view;
      if (view) set({ view: { ...view, databases } });
    } finally {
      set({ saving: false });
    }
  };
  return {
    view: null,
    saving: false,
    // No `loading` flag: the page tells "not loaded yet" from `view === null` and keeps its own
    // load error, so a second flag only ever went stale.
    load: async () => set({ view: await ipc.mysqlGetView() }),
    saveSettings: (settings) => save(() => ipc.mysqlSaveSettings(settings)),
    saveCnf: (text) => save(() => ipc.mysqlSaveCnf(text)),
    changePassword: (current, next) => applyView(() => ipc.mysqlChangeRootPassword(current, next)),
    resetPassword: (next) => applyView(() => ipc.mysqlResetRootPassword(next)),
    createDatabase: (name) => applyDatabases(() => ipc.mysqlCreateDatabase(name)),
    dropDatabase: (name) => applyDatabases(() => ipc.mysqlDropDatabase(name)),
    refreshDatabases: () => applyDatabases(() => ipc.mysqlDatabases()),
  };
});
