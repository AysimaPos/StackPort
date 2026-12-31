import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, expect, test, vi } from 'vitest';
import { DatabasesCard } from '../../features/mysql/DatabasesCard';
import { askUser, useConfirm } from '../../stores/confirm';
import { ConfirmHost } from './ConfirmHost';

const question = { title: 'blog silinsin mi?', body: 'Geri alınamaz.', action: 'Sil', danger: true };

beforeEach(() => useConfirm.setState(useConfirm.getInitialState(), true));

/** In the real window tauri-plugin-dialog replaces `window.confirm` with an async function. Its
 *  promise is truthy, so `if (!window.confirm(…)) return` never returned: one click dropped a
 *  database. jsdom has the browser's version, which is why no test saw it. */
test('nothing is dropped before the user has agreed', async () => {
  vi.spyOn(window, 'confirm').mockImplementation((() => Promise.resolve(false)) as unknown as typeof confirm);
  const onDrop = vi.fn().mockResolvedValue(true);
  render(
    <>
      <DatabasesCard
        databases={[{ name: 'blog', sizeMb: 3, system: false }]}
        running
        databasesError={null}
        saving={false}
        onCreate={vi.fn()}
        onDrop={onDrop}
      />
      <ConfirmHost />
    </>,
  );
  await userEvent.click(screen.getByRole('button', { name: 'Sil' }));
  const dialog = await screen.findByRole('dialog', { name: 'blog veritabanı silinsin mi?' });
  expect(dialog).toHaveTextContent('Bu işlem geri alınamaz.');
  expect(onDrop).not.toHaveBeenCalled();

  await userEvent.click(screen.getByRole('button', { name: 'İptal' }));
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  expect(onDrop).not.toHaveBeenCalled();

  await userEvent.click(screen.getByRole('button', { name: 'Sil' }));
  const [, agree] = screen.getAllByRole('button', { name: 'Sil' });
  await userEvent.click(agree as HTMLElement);
  await waitFor(() => expect(onDrop).toHaveBeenCalledExactlyOnceWith('blog'));
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
});

test('Escape means no', async () => {
  render(<ConfirmHost />);
  const answer = askUser(question);
  await screen.findByRole('dialog');
  await userEvent.keyboard('{Escape}');
  await expect(answer).resolves.toBe(false);
});

test('a newer question answers the one it replaces with no', async () => {
  render(<ConfirmHost />);
  const first = askUser(question);
  const second = askUser({ ...question, title: 'shop silinsin mi?' });
  await expect(first).resolves.toBe(false);
  await screen.findByRole('dialog', { name: 'shop silinsin mi?' });
  await userEvent.click(screen.getByRole('button', { name: 'Sil' }));
  await expect(second).resolves.toBe(true);
});
