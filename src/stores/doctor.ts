import { create } from 'zustand';
import { ipc } from '../lib/ipc';
import type { FixId, SystemDoctorReport } from '../types';

interface DoctorState {
  /** The last report, kept between visits: the Dashboard shows it without running the checks,
   *  which shell out to `lsof`, `security`, `defaults` and `pgrep`. */
  report: SystemDoctorReport | null;
  loading: boolean;
  /** Which fix is running right now, WITH its subject — one at a time, so exactly the row it
   *  belongs to shows the spinner. Two orphan processes share `fix: 'stopProcess'` and differ only
   *  by `key` (the pid), so the id alone cannot name the row. */
  fixing: { fix: FixId; key: string | null } | null;
  run: () => Promise<void>;
  fix: (fix: FixId, key: string | null) => Promise<void>;
}

export const useDoctorStore = create<DoctorState>()((set, get) => ({
  report: null,
  loading: false,
  fixing: null,
  // One pass at a time, in either direction: both actions write `report` and the slower call
  // wins, so a scan started before a fix landed would put the picture the machine had *before*
  // the repair back on screen. The page disables the buttons; this is the rule itself.
  run: async () => {
    if (get().loading || get().fixing) return;
    set({ loading: true });
    try {
      set({ report: await ipc.doctorRun() });
    } finally {
      set({ loading: false });
    }
  },
  // `doctor_fix` answers a fresh report, so one call both repairs and re-checks. A rejection
  // (a declined password dialog, a process that moved on) leaves the previous report in place.
  fix: async (fix, key) => {
    if (get().loading || get().fixing) return;
    set({ fixing: { fix, key } });
    try {
      set({ report: await ipc.doctorFix(fix, key) });
    } finally {
      set({ fixing: null });
    }
  },
}));
