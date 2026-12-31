import { t } from '../../i18n';
import type { ToastTone } from '../../stores/toasts';

/** `ssl_remove_firefox_policy` can succeed without changing anything (the CA can already be out of
 *  Firefox's Install list — see M8). The toast is worded from what the page knew *before* the
 *  call, so it never claims a removal that did not happen. */
export function firefoxRemoveOutcome(hadCa: boolean): { title: string; tone: ToastTone } {
  return hadCa
    ? { title: t('ssl.firefoxRemovedToast'), tone: 'ok' }
    : { title: t('ssl.firefoxNothingToRemove'), tone: 'info' };
}
