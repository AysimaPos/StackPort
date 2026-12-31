import { create } from 'zustand';
import { useShallow } from 'zustand/react/shallow';
import { ipc } from '../lib/ipc';
import type { ServiceStatus } from '../types';

interface ServicesState {
  byId: Record<string, ServiceStatus>;
  order: string[];
  busy: Record<string, boolean>;
  /** Monotonic tick. Every write that speaks for a *named* service — a `service:status` push, a
   *  start/stop/restart/reload answer, a bulk answer — stamps those ids in `appliedSeq` with the
   *  next tick. `refresh` captures the tick before its await and, when the list finally arrives,
   *  keeps every entry stamped after that point. Dropping the whole list instead would leave the
   *  dashboard showing one tile out of four whenever a single event landed mid-refresh. */
  seq: number;
  appliedSeq: Record<string, number>;
  refresh: () => Promise<void>;
  apply: (status: ServiceStatus) => void;
  start: (id: string) => Promise<ServiceStatus>;
  stop: (id: string) => Promise<ServiceStatus>;
  restart: (id: string) => Promise<ServiceStatus>;
  reload: (id: string) => Promise<ServiceStatus>;
  startAll: () => Promise<void>;
  stopAll: () => Promise<void>;
  setAutostart: (id: string, enabled: boolean) => Promise<void>;
}

/** The single writer for "here is the truth about these services, right now". Everything that is
 *  not a `services_list` snapshot goes through it, so there is one place that stamps ids. */
const applyStatuses = (s: ServicesState, statuses: ServiceStatus[]): Partial<ServicesState> => {
  const seq = s.seq + 1;
  const byId = { ...s.byId };
  const order = [...s.order];
  const appliedSeq = { ...s.appliedSeq };
  for (const status of statuses) {
    byId[status.id] = status;
    if (!order.includes(status.id)) order.push(status.id);
    appliedSeq[status.id] = seq;
  }
  return { byId, order, seq, appliedSeq };
};

const withBusy = async (
  set: (p: Partial<ServicesState> | ((s: ServicesState) => Partial<ServicesState>)) => void,
  id: string,
  run: () => Promise<ServiceStatus>,
) => {
  set((s) => ({ busy: { ...s.busy, [id]: true } }));
  try {
    const status = await run();
    set((s) => applyStatuses(s, [status]));
    return status;
  } finally {
    set((s) => {
      const busy = { ...s.busy };
      delete busy[id];
      return { busy };
    });
  }
};

/** A full snapshot merged over whatever landed while it was in flight: the list decides the order
 *  and every id it carries, except the ids a newer single-service write already claimed. */
const mergeList = (s: ServicesState, list: ServiceStatus[], since: number): Partial<ServicesState> => {
  const fresher = Object.keys(s.appliedSeq).filter((id) => (s.appliedSeq[id] ?? 0) > since);
  const byId = Object.fromEntries(list.map((x) => [x.id, x]));
  const order = list.map((x) => x.id);
  for (const id of fresher) {
    const kept = s.byId[id];
    if (!kept) continue;
    byId[id] = kept;
    if (!order.includes(id)) order.push(id);
  }
  return { byId, order };
};

export const useServicesStore = create<ServicesState>()((set, get) => ({
  byId: {},
  order: [],
  busy: {},
  seq: 0,
  appliedSeq: {},
  refresh: async () => {
    const since = get().seq;
    const list = await ipc.servicesList();
    set((s) => mergeList(s, list, since));
  },
  apply: (status) => set((s) => applyStatuses(s, [status])),
  start: (id) => withBusy(set, id, () => ipc.servicesStart(id)),
  stop: (id) => withBusy(set, id, () => ipc.servicesStop(id)),
  restart: (id) => withBusy(set, id, () => ipc.servicesRestart(id)),
  reload: (id) => withBusy(set, id, () => ipc.servicesReload(id)),
  startAll: async () => {
    const list = await ipc.servicesStartAll();
    set((s) => applyStatuses(s, list));
  },
  stopAll: async () => {
    const list = await ipc.servicesStopAll();
    set((s) => applyStatuses(s, list));
  },
  setAutostart: async (id, enabled) => {
    const status = await ipc.servicesSetAutostart(id, enabled);
    get().apply(status);
  },
}));

/** Ordered list for rendering; shallow-compared so unchanged lists do not re-render. */
export const useServiceList = (): ServiceStatus[] =>
  useServicesStore(useShallow((s) => s.order.map((id) => s.byId[id]).filter((x): x is ServiceStatus => !!x)));
