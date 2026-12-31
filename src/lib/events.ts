import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { IpcErrorPayload, JobUpdate, ServiceStatus, StepResult } from '../types';

export const EVENTS = {
  jobUpdate: 'job:update',
  packagesChanged: 'packages:changed',
  settingsChanged: 'settings:changed',
  serviceStatus: 'service:status',
  sitesChanged: 'sites:changed',
  appError: 'app:error',
  uninstallStep: 'uninstall:step',
} as const;

export const onJobUpdate = (cb: (update: JobUpdate) => void): Promise<UnlistenFn> =>
  listen<JobUpdate>(EVENTS.jobUpdate, (e) => cb(e.payload));
export const onPackagesChanged = (cb: () => void): Promise<UnlistenFn> =>
  listen(EVENTS.packagesChanged, () => cb());
export const onSettingsChanged = (cb: () => void): Promise<UnlistenFn> =>
  listen(EVENTS.settingsChanged, () => cb());
export const onServiceStatus = (cb: (status: ServiceStatus) => void): Promise<UnlistenFn> =>
  listen<ServiceStatus>(EVENTS.serviceStatus, (e) => cb(e.payload));
export const onSitesChanged = (cb: () => void): Promise<UnlistenFn> =>
  listen(EVENTS.sitesChanged, () => cb());
/** A failure with no command to reject: a service that would not autostart, a configure pass
 *  that failed at boot. One event per failure. */
export const onAppError = (cb: (error: IpcErrorPayload) => void): Promise<UnlistenFn> =>
  listen<IpcErrorPayload>(EVENTS.appError, (e) => cb(e.payload));
/** One line of the uninstall checklist. A run may end with a single `failed` result instead of
 *  one per planned step (ruling Q6), so a listener must key on `id`, not count. */
export const onUninstallStep = (cb: (step: StepResult) => void): Promise<UnlistenFn> =>
  listen<StepResult>(EVENTS.uninstallStep, (e) => cb(e.payload));
