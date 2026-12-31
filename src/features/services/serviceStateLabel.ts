import { t } from '../../i18n';
import type { ServiceState } from '../../types';

const stateLabel: Record<ServiceState, () => string> = {
  stopped: () => t('services.state.stopped'),
  starting: () => t('services.state.starting'),
  running: () => t('services.state.running'),
  stopping: () => t('services.state.stopping'),
  failed: () => t('services.state.failed'),
};

/** Shared by ServiceCard and DashboardPage so the two stay in sync. */
export const serviceStateLabel = (state: ServiceState): string => stateLabel[state]();

/** What the action button says *instead of* its own verb while the service is moving. Only the
 *  two transitional states have one — everywhere else the button names the action it performs,
 *  so the caller falls back to that. Kept here so there is exactly one ServiceState → word map. */
const busyLabel: Partial<Record<ServiceState, () => string>> = {
  starting: () => t('services.startingBusy'),
  stopping: () => t('services.stoppingBusy'),
};

export const serviceBusyLabel = (state: ServiceState): string | null => busyLabel[state]?.() ?? null;
