import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { ToastHost } from '../../components/Toast/ToastHost';
import { useDirtyStore } from '../../stores/dirty';
import { usePhpConfigStore } from '../../stores/phpConfig';
import { useToasts } from '../../stores/toasts';
import type { PhpConfigView } from '../../types';
import { PhpPage } from './PhpPage';
import { catalog, mock, view } from './PhpPage.fixtures';

beforeEach(() => {
  usePhpConfigStore.setState({ series: [], selected: null, view: null, loading: false, saving: false });
  // Toasts outlive their test (a real 6s timer clears them, not unmount) — same pattern as
  // NginxPage.test.tsx / ServicesPage.test.tsx.
  useToasts.setState({ toasts: [] });
  useDirtyStore.setState({ flags: {} });
});

test('lists installed series as tabs, loads the newest and shows its files', async () => {
  mock({});
  render(<PhpPage />);
  expect(await screen.findByRole('tab', { name: 'PHP 8.4' })).toHaveAttribute('aria-selected', 'true');
  expect(screen.getByRole('tab', { name: 'PHP 8.3' })).toHaveAttribute('aria-selected', 'false');
  expect(await screen.findByLabelText('memory_limit')).toHaveValue('512M');
  expect(screen.getByLabelText('pm.max_children')).toHaveValue(10);
  expect(screen.getByText('mbstring')).toBeInTheDocument();
  expect(screen.getByRole('region', { name: 'php.ini' })).toHaveTextContent('memory_limit = 512M');
  await userEvent.click(screen.getByRole('tab', { name: 'PHP 8.3' }));
  await waitFor(() =>
    expect(screen.getByRole('tab', { name: 'PHP 8.3' })).toHaveAttribute('aria-selected', 'true'),
  );
});

test('without an installed PHP the page says so', async () => {
  mockIPC((cmd) => (cmd === 'packages_catalog' ? [] : undefined));
  render(<PhpPage />);
  expect(
    await screen.findByText('Kurulu PHP yok. Önce Servisler ekranından bir sürüm kur.'),
  ).toBeInTheDocument();
});

test('saving the settings form sends the edited values and reports the reload', async () => {
  const calls = mock({
    php_save_settings: (args) => ({
      view: { ...view('8.4'), settings: (args as { settings: PhpConfigView['settings'] }).settings },
      output: '',
      reloaded: true,
      reloadError: null,
    }),
  });
  render(
    <>
      <PhpPage />
      <ToastHost />
    </>,
  );
  const input = await screen.findByLabelText('memory_limit');
  const save = screen.getByRole('button', { name: 'Ayarları kaydet' });
  expect(save).toBeDisabled();
  await userEvent.clear(input);
  await userEvent.type(input, '1G');
  await userEvent.click(screen.getByLabelText('display_errors'));
  expect(save).toBeEnabled();
  await userEvent.click(save);
  await waitFor(() => expect(calls.some(([c]) => c === 'php_save_settings')).toBe(true));
  const [, args] = calls.find(([c]) => c === 'php_save_settings') as [
    string,
    { series: string; settings: PhpConfigView['settings'] },
  ];
  expect(args.series).toBe('8.4');
  expect(args.settings.memoryLimit).toBe('1G');
  expect(args.settings.displayErrors).toBe(false);
  expect(await screen.findByText('PHP 8.4 kaydedildi ve php-fpm yeniden yüklendi')).toBeInTheDocument();
});

test('the pool form sends pm and numbers as numbers', async () => {
  const calls = mock({
    php_save_pool: (args) => ({
      view: { ...view('8.4'), pool: (args as { pool: PhpConfigView['pool'] }).pool },
      output: 'NOTICE: test is successful',
      reloaded: false,
      reloadError: null,
    }),
  });
  render(
    <>
      <PhpPage />
      <ToastHost />
    </>,
  );
  const children = await screen.findByLabelText('pm.max_children');
  await userEvent.clear(children);
  await userEvent.type(children, '20');
  await userEvent.selectOptions(screen.getByLabelText('pm'), 'static');
  await userEvent.click(screen.getByRole('button', { name: 'Havuzu kaydet' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'php_save_pool')).toBe(true));
  const [, args] = calls.find(([c]) => c === 'php_save_pool') as [string, { pool: PhpConfigView['pool'] }];
  expect(args.pool.maxChildren).toBe(20);
  expect(args.pool.pm).toBe('static');
  expect(
    await screen.findByText(
      'PHP 8.4 kaydedildi; php-fpm çalışmadığı için bir sonraki başlatmada geçerli olur',
    ),
  ).toBeInTheDocument();
});

test('a rejected save shows the validator output inline and keeps the draft', async () => {
  mock({
    php_save_settings: () =>
      Promise.reject({
        kind: 'configInvalid',
        message: 'php.ini geçersiz',
        hint: 'Hatalı satır çıktıda görünür; değeri düzeltip tekrar kaydet',
        details: 'PHP:  syntax error, unexpected end of file',
      }),
  });
  render(<PhpPage />);
  const input = await screen.findByLabelText('memory_limit');
  await userEvent.type(input, 'X');
  await userEvent.click(screen.getByRole('button', { name: 'Ayarları kaydet' }));
  const alert = await screen.findByRole('alert');
  expect(alert).toHaveTextContent('Doğrulama başarısız');
  expect(alert).toHaveTextContent('php.ini geçersiz');
  expect(alert).toHaveTextContent('syntax error, unexpected end of file');
  expect(screen.getByLabelText('memory_limit')).toHaveValue('512MX');
});

test('a failed load shows the error with a retry instead of claiming no PHP is installed', async () => {
  let failing = true;
  const calls: string[] = [];
  mockIPC((cmd, args) => {
    calls.push(cmd);
    if (cmd === 'packages_catalog') return catalog;
    if (cmd === 'php_get_config')
      return failing
        ? Promise.reject({ kind: 'io', message: 'php.ini okunamadı', hint: 'Dosya izinlerini kontrol et' })
        : view((args as { series: string }).series);
    return undefined;
  });
  render(<PhpPage />);
  const alert = await screen.findByRole('alert');
  expect(alert).toHaveTextContent('php.ini okunamadı');
  expect(alert).toHaveTextContent('Dosya izinlerini kontrol et');
  expect(
    screen.queryByText('Kurulu PHP yok. Önce Servisler ekranından bir sürüm kur.'),
  ).not.toBeInTheDocument();
  failing = false;
  await userEvent.click(screen.getByRole('button', { name: 'Tekrar dene' }));
  expect(await screen.findByLabelText('memory_limit')).toHaveValue('512M');
  expect(screen.queryByRole('alert')).not.toBeInTheDocument();
});

test('a saved-but-not-applied result shows the not-applied wording', async () => {
  mock({
    php_save_settings: () => ({
      view: view('8.4'),
      output: '',
      reloaded: false,
      reloadError: {
        kind: 'configInvalid',
        message: 'php.ini geçersiz',
        hint: 'Hatalı satırı düzelt',
        details: 'PHP:  syntax error, unexpected end of file',
      },
    }),
  });
  render(
    <>
      <PhpPage />
      <ToastHost />
    </>,
  );
  await userEvent.type(await screen.findByLabelText('memory_limit'), 'X');
  await userEvent.click(screen.getByRole('button', { name: 'Ayarları kaydet' }));

  // The file on disk is the one the user just wrote, and it is not in effect.
  expect(await screen.findByText('PHP 8.4 kaydedildi ama uygulanamadı')).toBeInTheDocument();
  expect(screen.queryByText('PHP 8.4 kaydedildi ama php-fpm yeniden yüklenemedi')).toBeNull();
});

test('a reload that failed after a good render keeps the reload wording', async () => {
  mock({
    php_save_settings: () => ({
      view: view('8.4'),
      output: '',
      reloaded: false,
      reloadError: {
        kind: 'io',
        message: 'php-fpm soketi okunamadı',
        hint: 'Servisi yeniden başlat',
        details: 'No such file or directory',
      },
    }),
  });
  render(
    <>
      <PhpPage />
      <ToastHost />
    </>,
  );
  await userEvent.type(await screen.findByLabelText('memory_limit'), 'X');
  await userEvent.click(screen.getByRole('button', { name: 'Ayarları kaydet' }));

  // The render was fine; only the reload failed — and the user is told what actually broke
  // instead of being handed a config-shaped sentence.
  const toast = await screen.findByText('PHP 8.4 kaydedildi ama php-fpm yeniden yüklenemedi');
  expect(toast).toBeInTheDocument();
  expect(screen.getByText(/php-fpm soketi okunamadı/)).toBeInTheDocument();
  expect(screen.queryByText('PHP 8.4 kaydedildi ama uygulanamadı')).toBeNull();
});

test('a reload that died on a signal also keeps the reload wording', async () => {
  mock({
    php_save_settings: () => ({
      view: view('8.4'),
      output: '',
      reloaded: false,
      reloadError: {
        kind: 'processFailed',
        message: 'php-fpm sinyale yanıt vermedi',
        details: 'signal 15 sent, process still alive',
      },
    }),
  });
  render(
    <>
      <PhpPage />
      <ToastHost />
    </>,
  );
  await userEvent.type(await screen.findByLabelText('memory_limit'), 'X');
  await userEvent.click(screen.getByRole('button', { name: 'Ayarları kaydet' }));

  expect(await screen.findByText('PHP 8.4 kaydedildi ama php-fpm yeniden yüklenemedi')).toBeInTheDocument();
  expect(screen.getByText(/sinyale yanıt vermedi/)).toBeInTheDocument();
});
