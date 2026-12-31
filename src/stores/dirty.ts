import { useEffect } from 'react';
import { create } from 'zustand';

interface DirtyState {
  flags: Record<string, boolean>;
  set: (key: string, dirty: boolean) => void;
  clear: (key: string) => void;
}

/** Which editors currently hold unsaved changes, keyed by editor. */
export const useDirtyStore = create<DirtyState>()((set) => ({
  flags: {},
  set: (key, dirty) =>
    set((s) => (s.flags[key] === dirty ? s : { flags: { ...s.flags, [key]: dirty } })),
  clear: (key) =>
    set((s) => {
      if (!(key in s.flags)) return s;
      const flags = { ...s.flags };
      delete flags[key];
      return { flags };
    }),
}));

export const hasUnsavedChanges = (): boolean =>
  Object.values(useDirtyStore.getState().flags).some(Boolean);

/** Reports an editor's dirty state while it is mounted. */
export function useDirtyGuard(key: string, dirty: boolean): void {
  const set = useDirtyStore((s) => s.set);
  const clear = useDirtyStore((s) => s.clear);
  useEffect(() => {
    set(key, dirty);
  }, [key, dirty, set]);
  useEffect(() => () => clear(key), [key, clear]);
}
