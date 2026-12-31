import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { ToastHost } from '../../components/Toast/ToastHost';
import { useDirtyStore } from '../../stores/dirty';
import { useMysqlConfigStore } from '../../stores/mysqlConfig';
import { useServicesStore } from '../../stores/services';
import { useToasts } from '../../stores/toasts';
import type { MysqlView } from '../../types';
import { MysqlPage } from './MysqlPage';
import { mock, mysqlStatus, originalClipboard, view } from './MysqlPage.fixtures';
import { stubConfirm } from '../../test/confirm';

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

test('shows status, connection info, databases and settings', async () => {
  mock({});
  render(<MysqlPage />);
  expect(await screen.findByText('8.4.11')).toBeInTheDocument();
  expect(screen.getAllByText('3306').length).toBeGreaterThanOrEqual(2);
  expect(screen.getByText(/DB_CONNECTION=mysql/)).toBeInTheDocument();
  const mysqlRow = screen.getByText('mysql').closest('tr') as HTMLElement;
  expect(within(mysqlRow).getByText('sistem')).toBeInTheDocument();
  expect(screen.getByText('shop')).toBeInTheDocument();
  expect(screen.getByLabelText('max_connections')).toHaveValue(50);
});

test('without mysql installed the page points to the Services screen', async () => {
  mock({}, { ...view, installed: false, databases: null });
  render(<MysqlPage />);
  expect(await screen.findByText('MySQL kurulu değil. Önce Servisler ekranından kur.')).toBeInTheDocument();
  expect(screen.queryByLabelText('max_connections')).not.toBeInTheDocument();
});

test('a running server whose database listing failed explains why instead of asking to start it', async () => {
  mock(
    {},
    {
      ...view,
      databases: null,
      databasesError: {
        message: 'Veritabanı sorgusu başarısız',
        hint: 'Root şifresi sunucuyla eşleşmiyor olabilir',
      },
    },
  );
  render(<MysqlPage />);
  expect(await screen.findByText('Veritabanları listelenemedi')).toBeInTheDocument();
  expect(screen.getByText('Veritabanı sorgusu başarısız')).toBeInTheDocument();
  expect(screen.getByText('Root şifresi sunucuyla eşleşmiyor olabilir')).toBeInTheDocument();
  expect(screen.queryByText("Veritabanlarını görmek için MySQL'i başlat.")).not.toBeInTheDocument();
});

test('creating a database validates the name and calls the command', async () => {
  const calls = mock({
    mysql_create_database: (args) => [
      ...(view.databases ?? []),
      { name: (args as { name: string }).name, sizeMb: 0, system: false },
    ],
  });
  render(
    <>
      <MysqlPage />
      <ToastHost />
    </>,
  );
  const input = await screen.findByLabelText('Yeni veritabanı adı');
  const create = screen.getByRole('button', { name: 'Oluştur' });
  await userEvent.type(input, 'bad name');
  expect(create).toBeDisabled();
  await userEvent.clear(input);
  await userEvent.type(input, 'blog');
  expect(create).toBeEnabled();
  await userEvent.click(create);
  await waitFor(() => expect(calls.some(([c]) => c === 'mysql_create_database')).toBe(true));
  const [, args] = calls.find(([c]) => c === 'mysql_create_database') as [string, { name: string }];
  expect(args.name).toBe('blog');
  expect(await screen.findByText('blog oluşturuldu')).toBeInTheDocument();
});

test('dropping asks first and never offers system schemas', async () => {
  const calls = mock({
    mysql_drop_database: () => (view.databases ?? []).filter((d) => d.name !== 'shop'),
  });
  render(
    <>
      <MysqlPage />
      <ToastHost />
    </>,
  );
  await screen.findByText('shop');
  const mysqlRow = screen.getByText('mysql').closest('tr') as HTMLElement;
  expect(within(mysqlRow).queryByRole('button', { name: 'Sil' })).not.toBeInTheDocument();
  const confirm = stubConfirm(false);
  await userEvent.click(screen.getByRole('button', { name: 'Sil' }));
  expect(confirm).toHaveBeenCalledWith('shop veritabanı silinsin mi? Bu işlem geri alınamaz.');
  expect(calls.some(([c]) => c === 'mysql_drop_database')).toBe(false);
  confirm.mockReturnValue(true);
  await userEvent.click(screen.getByRole('button', { name: 'Sil' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'mysql_drop_database')).toBe(true));
  expect(await screen.findByText('shop silindi')).toBeInTheDocument();
});

test('a MySQL operation in flight also locks the Start button until it settles', async () => {
  let resolveReset!: (v: MysqlView) => void;
  const pending = new Promise<MysqlView>((resolve) => {
    resolveReset = resolve;
  });
  const calls = mock({ mysql_reset_root_password: () => pending }, view, {
    ...mysqlStatus,
    state: 'stopped',
  });
  render(<MysqlPage />);
  const form = within(await screen.findByRole('form', { name: 'Şifreyi sıfırla' }));
  await userEvent.type(form.getByLabelText('Yeni şifre'), 'secret1');
  await userEvent.type(form.getByLabelText('Yeni şifre (tekrar)'), 'secret1');
  stubConfirm(true);
  await userEvent.click(form.getByRole('button', { name: 'Şifreyi sıfırla' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'mysql_reset_root_password')).toBe(true));
  expect(screen.getByRole('button', { name: 'Başlat' })).toBeDisabled();
  resolveReset({ ...view, running: false, connection: { ...view.connection, passwordSet: true } });
  await waitFor(() => expect(screen.getByRole('button', { name: 'Başlat' })).toBeEnabled());
});

test('copy buttons write to the clipboard', async () => {
  Object.assign(navigator, { clipboard: { writeText: vi.fn() } });
  mock({});
  render(
    <>
      <MysqlPage />
      <ToastHost />
    </>,
  );
  await screen.findByLabelText('max_connections');
  await userEvent.click(screen.getByRole('button', { name: 'Kopyala: Port' }));
  expect(navigator.clipboard.writeText).toHaveBeenCalledWith('3306');
  expect(await screen.findByText('Kopyalandı')).toBeInTheDocument();
});

test('a failed load shows the error with a retry instead of loading forever', async () => {
  let failing = true;
  mockIPC((cmd) => {
    if (cmd === 'services_list') return [mysqlStatus];
    if (cmd === 'mysql_get_view')
      return failing
        ? Promise.reject({ kind: 'io', message: 'my.cnf okunamadı', hint: 'Kök klasörü kontrol et' })
        : view;
    return undefined;
  });
  render(<MysqlPage />);
  const alert = await screen.findByRole('alert');
  expect(alert).toHaveTextContent('my.cnf okunamadı');
  expect(alert).toHaveTextContent('Kök klasörü kontrol et');
  expect(screen.queryByText('Yükleniyor…')).not.toBeInTheDocument();
  failing = false;
  await userEvent.click(screen.getByRole('button', { name: 'Tekrar dene' }));
  expect(await screen.findByLabelText('max_connections')).toHaveValue(50);
  expect(screen.queryByRole('alert')).not.toBeInTheDocument();
});

test('starting mysql refetches the view so the databases table appears', async () => {
  let views = 0;
  mockIPC((cmd) => {
    if (cmd === 'mysql_get_view') {
      views += 1;
      return views === 1 ? { ...view, running: false, databases: null } : view;
    }
    if (cmd === 'services_list') return [{ ...mysqlStatus, state: 'stopped' }];
    if (cmd === 'services_start') return { ...mysqlStatus, state: 'running' };
    return undefined;
  });
  render(<MysqlPage />);
  expect(await screen.findByText("Veritabanlarını görmek için MySQL'i başlat.")).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Başlat' }));
  await waitFor(() => expect(views).toBeGreaterThanOrEqual(2));
  expect(await screen.findByText('shop')).toBeInTheDocument();
});

test('stopping mysql refetches the view so the databases table reflects the stopped server', async () => {
  let views = 0;
  mockIPC((cmd) => {
    if (cmd === 'mysql_get_view') {
      views += 1;
      return views === 1 ? view : { ...view, running: false, databases: null };
    }
    if (cmd === 'services_list') return [mysqlStatus];
    if (cmd === 'services_stop') return { ...mysqlStatus, state: 'stopped' };
    return undefined;
  });
  render(<MysqlPage />);
  expect(await screen.findByText('shop')).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Durdur' }));
  await waitFor(() => expect(views).toBeGreaterThanOrEqual(2));
  expect(await screen.findByText("Veritabanlarını görmek için MySQL'i başlat.")).toBeInTheDocument();
});

test('the phpMyAdmin button is disabled when no url is available', async () => {
  mock({}, { ...view, phpmyadminUrl: null });
  render(<MysqlPage />);
  await screen.findByLabelText('max_connections');
  expect(screen.getByRole('button', { name: "phpMyAdmin'i aç" })).toBeDisabled();
});
