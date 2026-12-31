import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ToastHost } from '../../components/Toast/ToastHost';
import { useDirtyStore } from '../../stores/dirty';
import { usePhpConfigStore } from '../../stores/phpConfig';
import { useToasts } from '../../stores/toasts';
import { PhpPage } from './PhpPage';
import { mock, view } from './PhpPage.fixtures';
import { UNSAVED, stubConfirm } from '../../test/confirm';

beforeEach(() => {
  usePhpConfigStore.setState({ series: [], selected: null, view: null, loading: false, saving: false });
  // Toasts outlive their test (a real 6s timer clears them, not unmount) — same pattern as
  // NginxPage.test.tsx / ServicesPage.test.tsx.
  useToasts.setState({ toasts: [] });
  useDirtyStore.setState({ flags: {} });
});

test('resetting php.ini asks first and then calls the reset command', async () => {
  const calls = mock({
    php_reset_ini: () => ({ view: view('8.4'), output: '', reloaded: true, reloadError: null }),
  });
  const confirm = stubConfirm(false);
  render(
    <>
      <PhpPage />
      <ToastHost />
    </>,
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Varsayılana dön' }));
  expect(calls.some(([c]) => c === 'php_reset_ini')).toBe(false);
  confirm.mockReturnValue(true);
  await userEvent.click(screen.getByRole('button', { name: 'Varsayılana dön' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'php_reset_ini')).toBe(true));
});

test('switching series while a form is dirty asks first and keeps the draft on "no"', async () => {
  mock({});
  render(<PhpPage />);
  const input = await screen.findByLabelText('memory_limit');
  await userEvent.type(input, 'X');
  const confirm = stubConfirm(false);
  await userEvent.click(screen.getByRole('tab', { name: 'PHP 8.3' }));
  expect(confirm).toHaveBeenCalledWith(UNSAVED);
  expect(screen.getByRole('tab', { name: 'PHP 8.4' })).toHaveAttribute('aria-selected', 'true');
  expect(screen.getByLabelText('memory_limit')).toHaveValue('512MX');
  confirm.mockReturnValue(true);
  await userEvent.click(screen.getByRole('tab', { name: 'PHP 8.3' }));
  await waitFor(() =>
    expect(screen.getByRole('tab', { name: 'PHP 8.3' })).toHaveAttribute('aria-selected', 'true'),
  );
});

test('switching series with the keyboard keeps the tab strip mounted and focused', async () => {
  mock({});
  render(<PhpPage />);
  const first = await screen.findByRole('tab', { name: 'PHP 8.4' });
  const strip = screen.getByRole('tablist');
  first.focus();
  await userEvent.keyboard('{ArrowRight}');
  await waitFor(() =>
    expect(screen.getByRole('tab', { name: 'PHP 8.3' })).toHaveAttribute('aria-selected', 'true'),
  );
  expect(await screen.findByLabelText('memory_limit')).toHaveValue('512M');
  // A remount would hand back a different DOM node — and drop the keyboard user to `body`.
  expect(screen.getByRole('tablist')).toBe(strip);
  expect(document.activeElement).toBe(screen.getByRole('tab', { name: 'PHP 8.3' }));
});

test('a form save that would discard the raw php.ini draft asks first', async () => {
  const calls = mock({
    php_save_settings: () => ({ view: view('8.4'), output: '', reloaded: true, reloadError: null }),
  });
  render(<PhpPage />);
  const input = await screen.findByLabelText('memory_limit');
  // The raw editor is dirtied through real input, never by poking the dirty store: its
  // `useDirtyGuard` effect flushes after the first paint and would overwrite a flag set by hand
  // whenever the machine is slow (the flake seen in full-suite runs). The raw editor and the
  // form are keyed on the same file, so saving one remounts (and silently discards) the other.
  const content = screen.getByRole('region', { name: 'php.ini' }).querySelector('.cm-content');
  await userEvent.click(content as Element);
  await userEvent.keyboard('x');
  await waitFor(() => expect(useDirtyStore.getState().flags['php-ini']).toBe(true));
  await userEvent.type(input, 'X');
  const confirm = stubConfirm(false);
  await userEvent.click(screen.getByRole('button', { name: 'Ayarları kaydet' }));
  expect(confirm).toHaveBeenCalledWith(UNSAVED);
  expect(calls.some(([c]) => c === 'php_save_settings')).toBe(false);
  expect(screen.getByLabelText('memory_limit')).toHaveValue('512MX');
  confirm.mockReturnValue(true);
  await userEvent.click(screen.getByRole('button', { name: 'Ayarları kaydet' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'php_save_settings')).toBe(true));
});

test('a raw php.ini save that would discard the form draft asks first', async () => {
  const calls = mock({
    php_save_ini: () => ({ view: view('8.4'), output: '', reloaded: true, reloadError: null }),
  });
  render(<PhpPage />);
  const input = await screen.findByLabelText('memory_limit');
  // Both editors are dirtied through real input (see the sibling test above for why the dirty
  // store is never poked by hand).
  await userEvent.type(input, 'X');
  await waitFor(() => expect(useDirtyStore.getState().flags['php-settings']).toBe(true));
  const content = screen.getByRole('region', { name: 'php.ini' }).querySelector('.cm-content');
  await userEvent.click(content as Element);
  await userEvent.keyboard('x');
  const save = screen.getByRole('button', { name: 'php.ini dosyasını kaydet' });
  await waitFor(() => expect(save).toBeEnabled());
  const confirm = stubConfirm(false);
  await userEvent.click(save);
  expect(confirm).toHaveBeenCalledWith(UNSAVED);
  expect(calls.some(([c]) => c === 'php_save_ini')).toBe(false);
});

test('the pool form is a different file, so it never asks about the php.ini editors', async () => {
  const calls = mock({
    php_save_pool: () => ({ view: view('8.4'), output: '', reloaded: true, reloadError: null }),
  });
  render(<PhpPage />);
  const children = await screen.findByLabelText('pm.max_children');
  // Both php.ini editors really dirty (never poked into the store — see above), so a prompt
  // here would be a genuine defect rather than a flag that a late effect may have cleared.
  await userEvent.type(screen.getByLabelText('memory_limit'), 'X');
  const content = screen.getByRole('region', { name: 'php.ini' }).querySelector('.cm-content');
  await userEvent.click(content as Element);
  await userEvent.keyboard('x');
  await waitFor(() => {
    expect(useDirtyStore.getState().flags['php-ini']).toBe(true);
    expect(useDirtyStore.getState().flags['php-settings']).toBe(true);
  });
  await userEvent.type(children, '0');
  const confirm = stubConfirm(false);
  await userEvent.click(screen.getByRole('button', { name: 'Havuzu kaydet' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'php_save_pool')).toBe(true));
  expect(confirm).not.toHaveBeenCalled();
});

test('clicking the series that is already selected neither prompts nor reloads', async () => {
  const calls = mock({});
  render(<PhpPage />);
  const input = await screen.findByLabelText('memory_limit');
  await userEvent.type(input, 'X');
  const loads = calls.filter(([c]) => c === 'php_get_config').length;
  const confirm = stubConfirm(false);
  await userEvent.click(screen.getByRole('tab', { name: 'PHP 8.4' }));
  expect(confirm).not.toHaveBeenCalled();
  expect(calls.filter(([c]) => c === 'php_get_config')).toHaveLength(loads);
  expect(screen.getByLabelText('memory_limit')).toHaveValue('512MX');
});

test('resetting with a dirty settings form asks exactly once', async () => {
  const calls = mock({
    php_reset_ini: () => ({ view: view('8.4'), output: '', reloaded: true, reloadError: null }),
  });
  render(<PhpPage />);
  const input = await screen.findByLabelText('memory_limit');
  await userEvent.type(input, 'X');
  await waitFor(() => expect(useDirtyStore.getState().flags['php-settings']).toBe(true));
  const confirm = stubConfirm(true);

  await userEvent.click(screen.getByRole('button', { name: 'Varsayılana dön' }));

  // One click, one dialog: the reset question and the unsaved-sibling warning are one sentence
  // pair, not two prompts stacked on top of each other.
  expect(confirm).toHaveBeenCalledTimes(1);
  const [asked] = confirm.mock.calls[0] as [string];
  expect(asked).toContain('php.ini varsayılan kopyadan geri yüklensin mi? Şimdiki dosyanın yedeği alınır.');
  expect(asked).toContain(UNSAVED);
  await waitFor(() => expect(calls.some(([c]) => c === 'php_reset_ini')).toBe(true));
});
