import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ToastHost } from '../../components/Toast/ToastHost';
import { useDirtyStore } from '../../stores/dirty';
import { useMysqlConfigStore } from '../../stores/mysqlConfig';
import { useServicesStore } from '../../stores/services';
import { useToasts } from '../../stores/toasts';
import type { MysqlView } from '../../types';
import { MysqlPage } from './MysqlPage';
import { mock, mysqlStatus, originalClipboard, view } from './MysqlPage.fixtures';
import { UNSAVED, stubConfirm } from '../../test/confirm';

beforeEach(() => {
  useMysqlConfigStore.setState({ view: null, saving: false });
  useServicesStore.setState({ byId: {}, order: [], busy: {} });
  // Toasts outlive their test (a real 6s timer clears them, not unmount) — same pattern as
  // NginxPage.test.tsx / PhpPage.test.tsx.
  useToasts.setState({ toasts: [] });
  useDirtyStore.setState({ flags: {} });
});

afterEach(() => {
  // The clipboard test replaces `navigator.clipboard` with a stub; put the original back so it
  // cannot leak into later tests (or other files, since jsdom's `navigator` is shared per worker).
  Object.assign(navigator, { clipboard: originalClipboard });
});

test('saving settings sends camelCase values and shows the restart banner', async () => {
  const calls = mock({
    mysql_save_settings: (args) => ({
      view: { ...view, settings: (args as { settings: MysqlView['settings'] }).settings },
      output: '',
      restartRequired: true,
    }),
    services_restart: () => ({ ...mysqlStatus }),
  });
  render(
    <>
      <MysqlPage />
      <ToastHost />
    </>,
  );
  const connections = await screen.findByLabelText('max_connections');
  await userEvent.clear(connections);
  await userEvent.type(connections, '80');
  await userEvent.click(screen.getByRole('button', { name: 'Ayarları kaydet' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'mysql_save_settings')).toBe(true));
  const [, args] = calls.find(([c]) => c === 'mysql_save_settings') as [
    string,
    { settings: MysqlView['settings'] },
  ];
  expect(args.settings.maxConnections).toBe(80);
  expect(
    await screen.findByText("my.cnf değişti. Geçerli olması için MySQL'i yeniden başlat."),
  ).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Yeniden başlat' }));
  await waitFor(() =>
    expect(calls.some(([c, a]) => c === 'services_restart' && (a as { id: string }).id === 'mysql-8.4')).toBe(
      true,
    ),
  );
});

test('a rejected my.cnf shows the validator output inline', async () => {
  mock({
    mysql_save_settings: () =>
      Promise.reject({ kind: 'configInvalid', message: 'my.cnf geçersiz', details: '[ERROR] Wrong group' }),
  });
  render(<MysqlPage />);
  const connections = await screen.findByLabelText('max_connections');
  await userEvent.clear(connections);
  await userEvent.type(connections, '80');
  await userEvent.click(screen.getByRole('button', { name: 'Ayarları kaydet' }));
  const alert = await screen.findByRole('alert');
  expect(alert).toHaveTextContent('my.cnf geçersiz');
  expect(alert).toHaveTextContent('[ERROR]');
});

test('the restart-required banner hides while stopped and clears once mysql starts again', async () => {
  const calls = mock({
    mysql_save_settings: () => ({ view, output: '', restartRequired: true }),
    services_stop: () => ({ ...mysqlStatus, state: 'stopped' }),
    services_start: () => ({ ...mysqlStatus, state: 'running' }),
  });
  render(<MysqlPage />);
  const connections = await screen.findByLabelText('max_connections');
  await userEvent.clear(connections);
  await userEvent.type(connections, '80');
  await userEvent.click(screen.getByRole('button', { name: 'Ayarları kaydet' }));
  expect(
    await screen.findByText("my.cnf değişti. Geçerli olması için MySQL'i yeniden başlat."),
  ).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Durdur' }));
  await waitFor(() =>
    expect(
      screen.queryByText("my.cnf değişti. Geçerli olması için MySQL'i yeniden başlat."),
    ).not.toBeInTheDocument(),
  );
  await userEvent.click(screen.getByRole('button', { name: 'Başlat' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'services_start')).toBe(true));
  expect(
    screen.queryByText("my.cnf değişti. Geçerli olması için MySQL'i yeniden başlat."),
  ).not.toBeInTheDocument();
});

test('the restart banner survives a reload because the view carries it', async () => {
  // Nothing was saved in this session: the flag comes from `mysql_get_view` (the live my.cnf is
  // newer than the running mysqld), so a page reload — or another window — still sees it.
  mock({ services_restart: () => ({ ...mysqlStatus }) }, { ...view, restartRequired: true, running: true });
  render(<MysqlPage />);
  expect(
    await screen.findByText("my.cnf değişti. Geçerli olması için MySQL'i yeniden başlat."),
  ).toBeInTheDocument();
});

test('a view that carries no restart flag shows no banner', async () => {
  mock({});
  render(<MysqlPage />);
  await screen.findByLabelText('max_connections');
  expect(
    screen.queryByText("my.cnf değişti. Geçerli olması için MySQL'i yeniden başlat."),
  ).not.toBeInTheDocument();
});

test('saving settings that would discard the raw my.cnf draft asks first', async () => {
  const calls = mock({
    mysql_save_settings: () => ({ view, output: '', restartRequired: false }),
  });
  render(<MysqlPage />);
  const connections = await screen.findByLabelText('max_connections');
  // Standing in for a hand-typed CodeMirror draft: the raw editor and the settings form are
  // both keyed on my.cnf, so saving one remounts (and silently discards) the other.
  useDirtyStore.getState().set('mysql-cnf', true);
  await userEvent.clear(connections);
  await userEvent.type(connections, '80');
  const confirm = stubConfirm(false);
  await userEvent.click(screen.getByRole('button', { name: 'Ayarları kaydet' }));
  expect(confirm).toHaveBeenCalledWith(UNSAVED);
  expect(calls.some(([c]) => c === 'mysql_save_settings')).toBe(false);
  confirm.mockReturnValue(true);
  await userEvent.click(screen.getByRole('button', { name: 'Ayarları kaydet' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'mysql_save_settings')).toBe(true));
});

test('saving the raw my.cnf editor sends the typed text and reports success', async () => {
  const calls = mock({
    mysql_save_cnf: (args) => ({
      view: { ...view, cnf: (args as { text: string }).text },
      output: '',
      restartRequired: false,
    }),
  });
  render(
    <>
      <MysqlPage />
      <ToastHost />
    </>,
  );
  await screen.findByLabelText('max_connections');
  const content = screen.getByRole('region', { name: 'my.cnf' }).querySelector('.cm-content');
  expect(content).not.toBeNull();
  await userEvent.click(content as Element);
  await userEvent.keyboard('X');
  const save = screen.getByRole('button', { name: 'my.cnf dosyasını kaydet' });
  await waitFor(() => expect(save).toBeEnabled());
  await userEvent.click(save);
  await waitFor(() => expect(calls.some(([c]) => c === 'mysql_save_cnf')).toBe(true));
  const [, args] = calls.find(([c]) => c === 'mysql_save_cnf') as [string, { text: string }];
  expect(args.text).toContain('X');
  expect(await screen.findByText('my.cnf kaydedildi')).toBeInTheDocument();
});
