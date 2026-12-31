import { t, type MessageKey } from '../i18n';
import { useServicesStore } from './services';
import { notifyError, useToasts } from './toasts';

const done = {
  start: 'toast.serviceStarted',
  stop: 'toast.serviceStopped',
  restart: 'toast.serviceRestarted',
  reload: 'toast.serviceReloaded',
} as const satisfies Record<string, MessageKey>;

/** Runs one action on a service and reports how it went, wherever it was asked for. Answers
 *  whether it worked, for a page that has more to refresh. */
export async function runServiceAction(id: string, action: keyof typeof done): Promise<boolean> {
  try {
    const { name } = await useServicesStore.getState()[action](id);
    useToasts.getState().push({ tone: 'ok', title: t(done[action], { name }) });
    return true;
  } catch (error) {
    notifyError(error);
    return false;
  }
}
