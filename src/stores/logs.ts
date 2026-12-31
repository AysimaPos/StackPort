import { create } from 'zustand';
import { ipc } from '../lib/ipc';
import type { LogSource } from '../types';

const MAX_TEXT = 512 * 1024;

interface LogsState {
  sources: LogSource[];
  selectedId: string | null;
  text: string;
  nextOffset: number | null;
  truncated: boolean;
  follow: boolean;
  loadSources: () => Promise<void>;
  select: (id: string) => Promise<void>;
  poll: () => Promise<void>;
  clear: () => Promise<void>;
  setFollow: (follow: boolean) => void;
}

export const useLogsStore = create<LogsState>()((set, get) => ({
  sources: [],
  selectedId: null,
  text: '',
  nextOffset: null,
  truncated: false,
  follow: true,
  loadSources: async () => set({ sources: await ipc.logsSources() }),
  select: async (id) => {
    set({ selectedId: id, text: '', nextOffset: null, truncated: false });
    const chunk = await ipc.logsRead(id);
    if (get().selectedId !== id) return;
    set({ text: chunk.text, nextOffset: chunk.nextOffset, truncated: chunk.truncated });
  },
  poll: async () => {
    const { selectedId, nextOffset } = get();
    if (!selectedId || nextOffset === null) return;
    const chunk = await ipc.logsRead(selectedId, nextOffset);
    if (get().selectedId !== selectedId) return;
    if (chunk.size < nextOffset) {
      // File was cleared or rotated: start over — including the note, which would otherwise sit
      // over a fresh short file claiming its head is missing.
      set({ text: chunk.text, nextOffset: chunk.nextOffset, truncated: chunk.truncated });
      return;
    }
    if (chunk.text.length === 0) return;
    const grown = get().text + chunk.text;
    const text = grown.slice(-MAX_TEXT);
    // The note is at its most true exactly here: the cap threw the head of the file away, so it
    // stays set for the rest of this source's session.
    set({ text, nextOffset: chunk.nextOffset, truncated: get().truncated || grown.length > MAX_TEXT });
  },
  clear: async () => {
    const { selectedId } = get();
    if (!selectedId) return;
    await ipc.logsClear(selectedId);
    set({ text: '', nextOffset: 0, truncated: false });
  },
  setFollow: (follow) => set({ follow }),
}));
