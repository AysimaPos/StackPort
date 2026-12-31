import type { IpcErrorPayload } from './errors';

export type ServiceState = 'stopped' | 'starting' | 'running' | 'stopping' | 'failed';

export interface ServiceStatus {
  id: string;
  name: string;
  kind: string;
  /** The running process's version, or what the next start would run when nothing is running. */
  version: string | null;
  /** A version installed since the process started, which a restart would switch to. */
  pendingVersion?: string;
  state: ServiceState;
  pid: number | null;
  startedAt: string | null;
  message: string | null;
  error: IpcErrorPayload | null;
  autostart: boolean;
  endpoint: string | null;
  restarts: number;
  /** Whether this service has a reload path that reapplies config without dropping connections;
   *  false for services where "reload" would either fail outright or just restart (MySQL, DNS). */
  supportsReload: boolean;
}

export const isServiceActive = (state: ServiceState): boolean =>
  state === 'starting' || state === 'running' || state === 'stopping';
