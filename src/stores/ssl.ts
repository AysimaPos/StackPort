import { create } from 'zustand';
import { ipc } from '../lib/ipc';
import type { SslView } from '../types';

interface SslState {
  view: SslView | null;
  loading: boolean;
  saving: boolean;
  load: () => Promise<void>;
  trust: () => Promise<void>;
  untrust: () => Promise<void>;
  applyFirefox: () => Promise<void>;
  removeFirefox: () => Promise<void>;
  regenerate: () => Promise<void>;
  renewSite: (id: string) => Promise<void>;
}

export const useSslStore = create<SslState>()((set) => {
  // Shared by every mutating action: `view` is only replaced once the call actually succeeds, so
  // a rejection (including a dismissed keychain dialog) leaves the last known-good view in place.
  const save = async (run: () => Promise<SslView>): Promise<void> => {
    set({ saving: true });
    try {
      set({ view: await run() });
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
        set({ view: await ipc.sslStatus() });
      } finally {
        set({ loading: false });
      }
    },
    trust: () => save(() => ipc.sslTrustCa()),
    untrust: () => save(() => ipc.sslUntrustCa()),
    applyFirefox: () => save(() => ipc.sslApplyFirefoxPolicy()),
    removeFirefox: () => save(() => ipc.sslRemoveFirefoxPolicy()),
    regenerate: () => save(() => ipc.sslRegenerateCa()),
    renewSite: (id) => save(() => ipc.sslRenewSite(id)),
  };
});
