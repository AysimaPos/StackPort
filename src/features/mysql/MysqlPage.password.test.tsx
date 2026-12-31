import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ToastHost } from '../../components/Toast/ToastHost';
import { useDirtyStore } from '../../stores/dirty';
import { useMysqlConfigStore } from '../../stores/mysqlConfig';
import { useServicesStore } from '../../stores/services';
import { useToasts } from '../../stores/toasts';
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

test('changing the root password requires matching entries, then confirms before submitting', async () => {
  const calls = mock({
    mysql_change_root_password: () => ({ ...view, connection: { ...view.connection, passwordSet: true } }),
  });
  render(
    <>
      <MysqlPage />
      <ToastHost />
    </>,
  );
  const form = within(await screen.findByRole('form', { name: 'Şifreyi değiştir' }));
  const next = form.getByLabelText('Yeni şifre');
  const confirmField = form.getByLabelText('Yeni şifre (tekrar)');
  await userEvent.type(next, 'secret1');
  await userEvent.type(confirmField, 'secret2');
  await userEvent.click(form.getByRole('button', { name: 'Şifreyi değiştir' }));
  expect(await screen.findByText('Şifreler eşleşmiyor')).toBeInTheDocument();
  expect(calls.some(([c]) => c === 'mysql_change_root_password')).toBe(false);
  await userEvent.clear(confirmField);
  await userEvent.type(confirmField, 'secret1');
  const confirm = stubConfirm(true);
  await userEvent.click(form.getByRole('button', { name: 'Şifreyi değiştir' }));
  expect(confirm).toHaveBeenCalledWith(
    'Root şifresi değiştirilsin mi? Bu şifreyi kullanan projelerin .env dosyasındaki DB_PASSWORD değerini de güncellemen gerekir. Şifre boş değilse phpMyAdmin girişte bu şifreyi sorar.',
  );
  await waitFor(() => expect(calls.some(([c]) => c === 'mysql_change_root_password')).toBe(true));
  const [, args] = calls.find(([c]) => c === 'mysql_change_root_password') as [
    string,
    { current: string; new: string },
  ];
  expect(args).toEqual({ current: '', new: 'secret1' });
  expect(await screen.findByText('Root şifresi değiştirildi')).toBeInTheDocument();
});

test('declining the password-change confirmation sends nothing and keeps the field values', async () => {
  const calls = mock({
    mysql_change_root_password: () => ({ ...view, connection: { ...view.connection, passwordSet: true } }),
  });
  render(<MysqlPage />);
  const form = within(await screen.findByRole('form', { name: 'Şifreyi değiştir' }));
  const current = form.getByLabelText('Mevcut şifre');
  const next = form.getByLabelText('Yeni şifre');
  const confirmField = form.getByLabelText('Yeni şifre (tekrar)');
  await userEvent.type(current, 'oldpw');
  await userEvent.type(next, 'secret1');
  await userEvent.type(confirmField, 'secret1');
  const confirm = stubConfirm(false);
  await userEvent.click(form.getByRole('button', { name: 'Şifreyi değiştir' }));
  expect(confirm).toHaveBeenCalled();
  expect(calls.some(([c]) => c === 'mysql_change_root_password')).toBe(false);
  expect(current).toHaveValue('oldpw');
  expect(next).toHaveValue('secret1');
  expect(confirmField).toHaveValue('secret1');
});

test('reset is offered only when the service is stopped', async () => {
  mock({}, view, { ...mysqlStatus, state: 'stopped' });
  render(<MysqlPage />);
  expect(await screen.findByRole('button', { name: 'Şifreyi sıfırla' })).toBeInTheDocument();
});

test('reset is hidden with a hint while mysql is running', async () => {
  mock({});
  render(<MysqlPage />);
  await screen.findByLabelText('max_connections');
  expect(screen.queryByRole('button', { name: 'Şifreyi sıfırla' })).not.toBeInTheDocument();
  expect(screen.getByText('Sıfırlama için MySQL durdurulmuş olmalı')).toBeInTheDocument();
});

test('resetting the password confirms first, then submits the new value', async () => {
  const calls = mock(
    {
      mysql_reset_root_password: () => ({
        ...view,
        running: false,
        connection: { ...view.connection, passwordSet: true },
      }),
    },
    view,
    { ...mysqlStatus, state: 'stopped' },
  );
  render(
    <>
      <MysqlPage />
      <ToastHost />
    </>,
  );
  const form = within(await screen.findByRole('form', { name: 'Şifreyi sıfırla' }));
  await userEvent.type(form.getByLabelText('Yeni şifre'), 'secret1');
  await userEvent.type(form.getByLabelText('Yeni şifre (tekrar)'), 'secret1');
  const confirm = stubConfirm(true);
  await userEvent.click(form.getByRole('button', { name: 'Şifreyi sıfırla' }));
  expect(confirm).toHaveBeenCalledWith(
    'Root şifresi sıfırlansın mı? Kısa süreli tek seferlik bir sunucu çalıştırılır.',
  );
  await waitFor(() => expect(calls.some(([c]) => c === 'mysql_reset_root_password')).toBe(true));
  const [, args] = calls.find(([c]) => c === 'mysql_reset_root_password') as [string, { new: string }];
  expect(args).toEqual({ new: 'secret1' });
  expect(await screen.findByText('Root şifresi sıfırlandı')).toBeInTheDocument();
});

test('declining the reset confirmation sends nothing', async () => {
  const calls = mock(
    {
      mysql_reset_root_password: () => ({
        ...view,
        running: false,
        connection: { ...view.connection, passwordSet: true },
      }),
    },
    view,
    { ...mysqlStatus, state: 'stopped' },
  );
  render(<MysqlPage />);
  const form = within(await screen.findByRole('form', { name: 'Şifreyi sıfırla' }));
  await userEvent.type(form.getByLabelText('Yeni şifre'), 'secret1');
  await userEvent.type(form.getByLabelText('Yeni şifre (tekrar)'), 'secret1');
  const confirm = stubConfirm(false);
  await userEvent.click(form.getByRole('button', { name: 'Şifreyi sıfırla' }));
  expect(confirm).toHaveBeenCalled();
  expect(calls.some(([c]) => c === 'mysql_reset_root_password')).toBe(false);
});

test('a mismatched reset shows the message without ever asking to confirm', async () => {
  const calls = mock({ mysql_reset_root_password: () => ({ ...view, running: false }) }, view, {
    ...mysqlStatus,
    state: 'stopped',
  });
  render(<MysqlPage />);
  const form = within(await screen.findByRole('form', { name: 'Şifreyi sıfırla' }));
  await userEvent.type(form.getByLabelText('Yeni şifre'), 'secret1');
  await userEvent.type(form.getByLabelText('Yeni şifre (tekrar)'), 'secret2');
  const confirm = stubConfirm(false);
  await userEvent.click(form.getByRole('button', { name: 'Şifreyi sıfırla' }));
  expect(await screen.findByText('Şifreler eşleşmiyor')).toBeInTheDocument();
  expect(confirm).not.toHaveBeenCalled();
  expect(calls.some(([c]) => c === 'mysql_reset_root_password')).toBe(false);
});

test('a rejected root password change is scoped to that form and clears once edited', async () => {
  mock({
    mysql_change_root_password: () =>
      Promise.reject({ kind: 'invalidInput', message: 'Mevcut şifre yanlış' }),
  });
  render(<MysqlPage />);
  const current = await screen.findByLabelText('Mevcut şifre');
  const next = screen.getByLabelText('Yeni şifre');
  const confirmField = screen.getByLabelText('Yeni şifre (tekrar)');
  await userEvent.type(next, 'secret1');
  await userEvent.type(confirmField, 'secret1');
  stubConfirm(true);
  await userEvent.click(screen.getByRole('button', { name: 'Şifreyi değiştir' }));
  const alert = await screen.findByRole('alert');
  expect(alert).toHaveTextContent('Mevcut şifre yanlış');
  await userEvent.type(current, 'x');
  expect(screen.queryByRole('alert')).not.toBeInTheDocument();
});
