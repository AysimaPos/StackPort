import { vi } from 'vitest';
import { useConfirm } from '../stores/confirm';

export const UNSAVED = 'Kaydedilmemiş değişiklikler var. Devam edersen bu değişiklikler kaybolur.';

/** Answers every `askUser` question without a dialog on screen. The mock receives the text the
 *  user would read: the question, then what to know before answering. `setup.ts` puts the real
 *  store back after each test. */
export function stubConfirm(answer: boolean) {
  const confirm = vi.fn<(text: string) => boolean>().mockReturnValue(answer);
  useConfirm.setState({
    ask: async ({ title, body }) => confirm(`${title}${title.endsWith('?') ? '' : '.'} ${body ?? ''}`.trim()),
  });
  return confirm;
}
