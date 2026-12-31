import { create } from 'zustand';
import { ipc } from '../lib/ipc';
import type { SetupInfo } from '../types';

interface SetupStoreState {
  info: SetupInfo | null;
  load: () => Promise<void>;
  chooseRoot: () => Promise<string | null>;
  createRoot: (path: string) => Promise<void>;
  complete: () => Promise<void>;
}

export const useSetupStore = create<SetupStoreState>()((set) => ({
  info: null,
  load: async () => set({ info: await ipc.setupGetState() }),
  chooseRoot: () => ipc.setupChooseRoot(),
  createRoot: async (path) => set({ info: await ipc.setupCreateRoot(path) }),
  complete: async () => set({ info: await ipc.setupComplete() }),
}));
