import { create } from 'zustand';
import { ipc } from '../lib/ipc';
import type { DnsTestResult, DnsView } from '../types';

interface DnsState {
  view: DnsView | null;
  loading: boolean;
  saving: boolean;
  test: DnsTestResult | null;
  load: () => Promise<void>;
  installResolvers: () => Promise<void>;
  addTld: (tld: string) => Promise<void>;
  removeTld: (tld: string) => Promise<void>;
  runTest: (host: string) => Promise<DnsTestResult>;
}

export const useDnsStore = create<DnsState>()((set) => {
  // Shared by every mutating action: `view` is only replaced once the call actually succeeds, so
  // a rejection (including a cancelled admin prompt) leaves the last known-good view in place.
  const save = async (run: () => Promise<DnsView>): Promise<void> => {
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
    test: null,
    load: async () => {
      set({ loading: true });
      try {
        set({ view: await ipc.dnsStatus() });
      } finally {
        set({ loading: false });
      }
    },
    installResolvers: () => save(() => ipc.dnsInstallResolvers()),
    addTld: (tld) => save(() => ipc.dnsAddTld(tld)),
    removeTld: (tld) => save(() => ipc.dnsRemoveTld(tld)),
    runTest: async (host) => {
      set({ saving: true });
      try {
        const result = await ipc.dnsTest(host);
        set({ test: result });
        return result;
      } finally {
        set({ saving: false });
      }
    },
  };
});
