import { t } from '../i18n';
import { askUser, type Question } from '../stores/confirm';
import { hasUnsavedChanges } from '../stores/dirty';

export const unsavedQuestion = (): Question => ({
  title: t('common.unsavedConfirm'),
  body: t('common.unsavedConfirmBody'),
  action: t('common.continue'),
  danger: true,
});

/** Asked before anything replaces the current page: true when there is nothing to lose, or when
 *  the user agrees to lose it. */
export const mayLeavePage = async (): Promise<boolean> =>
  !hasUnsavedChanges() || (await askUser(unsavedQuestion()));
