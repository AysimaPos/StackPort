import { create } from 'zustand';
import { ipc } from '../lib/ipc';
import type { NginxConfigView, NginxSaveResult, NginxSettings } from '../types';

interface NginxConfigState {
  view: NginxConfigView | null;
  loading: boolean;
  saving: boolean;
  load: () => Promise<void>;
  saveSettings: (settings: NginxSettings) => Promise<NginxSaveResult>;
  saveCustomHttp: (text: string) => Promise<NginxSaveResult>;
  test: () => Promise<string>;
}

export const useNginxConfigStore = create<NginxConfigState>()((set) => {
  const save = async (run: () => Promise<NginxSaveResult>): Promise<NginxSaveResult> => {
    set({ saving: true });
    try {
      const result = await run();
      set({ view: result.view });
      return result;
    } finally {
      set({ saving: false });
    }
  };
  return {
    view: null,
    loading: false,
    saving: false,
    load: async () => {
      set({ loading: true });
      try {
        set({ view: await ipc.nginxGetConfig() });
      } finally {
        set({ loading: false });
      }
    },
    saveSettings: (settings) => save(() => ipc.nginxSaveSettings(settings)),
    saveCustomHttp: (text) => save(() => ipc.nginxSaveCustomHttp(text)),
    test: () => ipc.nginxTestConfig(),
  };
});
