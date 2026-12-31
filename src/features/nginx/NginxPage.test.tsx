import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { ToastHost } from '../../components/Toast/ToastHost';
import { useNginxConfigStore } from '../../stores/nginxConfig';
import { useServicesStore } from '../../stores/services';
import { useToasts } from '../../stores/toasts';
import type { NginxConfigView, ServiceStatus } from '../../types';
import { NginxPage } from './NginxPage';

const view: NginxConfigView = {
  settings: {
    workerProcesses: 2,
    clientMaxBodySize: '256m',
    phpMyAdminClientMaxBodySize: '256m',
    gzip: true,
    keepaliveTimeout: 65,
  },
  httpPort: 80,
  installed: true,
  running: true,
  customPath: '/root/config/nginx/custom/http.conf',
  customHttp: '# mine\n',
  generated: [
    { name: 'nginx.conf', content: 'worker_processes 2;\n' },
    { name: 'sites/00-default.conf', content: 'server { listen 80; }\n' },
  ],
};
const nginxStatus: ServiceStatus = {
  id: 'nginx',
  name: 'Nginx 1.30.5',
  kind: 'nginx',
  version: '1.30.5',
  state: 'running',
  pid: 42,
  startedAt: null,
  message: null,
  error: null,
  autostart: true,
  endpoint: 'http://localhost',
  restarts: 0,
  supportsReload: true,
};

type Handler = (args: unknown) => unknown;
function mock(handlers: Record<string, Handler>, current: NginxConfigView = view) {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'nginx_get_config') return current;
    if (cmd === 'services_list') return [nginxStatus];
    return handlers[cmd]?.(args);
  });
  return calls;
}

beforeEach(() => {
  useNginxConfigStore.setState({ view: null, loading: false, saving: false });
  useServicesStore.setState({ byId: {}, order: [], busy: {} });
  // Toasts outlive their test (they clear on a real 6s timer, not on unmount), and the last
  // test's broad `findByRole('status')` would otherwise match a leftover toast too — same
  // pattern as ServicesPage.test.tsx.
  useToasts.setState({ toasts: [] });
});

test('shows status, port, the form values, the custom file and the generated previews', async () => {
  mock({});
  render(<NginxPage />);
  expect(await screen.findByLabelText('worker_processes')).toHaveValue(2);
  expect(screen.getByText('80')).toBeInTheDocument();
  expect(await screen.findByText('Çalışıyor')).toBeInTheDocument();
  expect(screen.getByRole('region', { name: 'custom/http.conf' })).toHaveTextContent('# mine');
  const preview = screen.getByRole('region', { name: 'nginx.conf' });
  expect(preview).toHaveAttribute('data-readonly', 'true');
  expect(preview).toHaveTextContent('worker_processes 2;');
  await userEvent.selectOptions(screen.getByLabelText('Üretilen dosyalar'), 'sites/00-default.conf');
  expect(screen.getByRole('region', { name: 'sites/00-default.conf' })).toHaveTextContent('listen 80;');
});

test('without nginx installed the page points to the Services screen', async () => {
  mock({}, { ...view, installed: false, generated: [] });
  render(<NginxPage />);
  expect(await screen.findByText('Nginx kurulu değil. Önce Servisler ekranından kur.')).toBeInTheDocument();
  expect(screen.queryByLabelText('worker_processes')).not.toBeInTheDocument();
});

test('saving the form sends camelCase settings and reports the reload', async () => {
  const calls = mock({
    nginx_save_settings: (args) => ({
      view: { ...view, settings: (args as { settings: NginxConfigView['settings'] }).settings },
      output: 'syntax is ok',
      reloaded: true,
      reloadError: null,
    }),
  });
  render(
    <>
      <NginxPage />
      <ToastHost />
    </>,
  );
  const workers = await screen.findByLabelText('worker_processes');
  const save = screen.getByRole('button', { name: 'Ayarları kaydet' });
  expect(save).toBeDisabled();
  await userEvent.clear(workers);
  await userEvent.type(workers, '4');
  await userEvent.click(screen.getByLabelText('gzip'));
  await userEvent.click(save);
  await waitFor(() => expect(calls.some(([c]) => c === 'nginx_save_settings')).toBe(true));
  const [, args] = calls.find(([c]) => c === 'nginx_save_settings') as [
    string,
    { settings: NginxConfigView['settings'] },
  ];
  expect(args.settings).toEqual({
    workerProcesses: 4,
    clientMaxBodySize: '256m',
    phpMyAdminClientMaxBodySize: '256m',
    gzip: false,
    keepaliveTimeout: 65,
  });
  expect(await screen.findByText('Nginx kaydedildi ve yeniden yüklendi')).toBeInTheDocument();
});

test('a rejected save shows the nginx output inline', async () => {
  mock({
    nginx_save_settings: () =>
      Promise.reject({
        kind: 'configInvalid',
        message: 'Nginx yapılandırması geçersiz',
        details: 'nginx: [emerg] invalid number of worker processes',
      }),
  });
  render(<NginxPage />);
  const workers = await screen.findByLabelText('worker_processes');
  await userEvent.clear(workers);
  await userEvent.type(workers, '9');
  await userEvent.click(screen.getByRole('button', { name: 'Ayarları kaydet' }));
  const alert = await screen.findByRole('alert');
  expect(alert).toHaveTextContent('Nginx yapılandırması geçersiz');
  expect(alert).toHaveTextContent('[emerg]');
});

test('test and reload buttons call their commands', async () => {
  const calls = mock({
    nginx_test_config: () => 'nginx: configuration file syntax is ok',
    services_reload: () => ({ ...nginxStatus }),
  });
  render(
    <>
      <NginxPage />
      <ToastHost />
    </>,
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Yapılandırmayı sına' }));
  expect(await screen.findByRole('status')).toHaveTextContent('syntax is ok');
  await userEvent.click(screen.getByRole('button', { name: 'Yeniden yükle' }));
  await waitFor(() =>
    expect(calls.some(([c, a]) => c === 'services_reload' && (a as { id: string }).id === 'nginx')).toBe(
      true,
    ),
  );
});

test('worker_processes is clamped to the range nginx accepts while typing', async () => {
  mock({});
  render(<NginxPage />);
  const workers = await screen.findByLabelText('worker_processes');
  await userEvent.clear(workers);
  await userEvent.type(workers, '99');
  expect(workers).toHaveValue(16);
});

test('a failed load shows the error with a retry instead of loading forever', async () => {
  let failing = true;
  mockIPC((cmd) => {
    if (cmd === 'services_list') return [nginxStatus];
    if (cmd === 'nginx_get_config')
      return failing
        ? Promise.reject({ kind: 'io', message: 'nginx.conf okunamadı', hint: 'Kök klasörü kontrol et' })
        : view;
    return undefined;
  });
  render(<NginxPage />);
  const alert = await screen.findByRole('alert');
  expect(alert).toHaveTextContent('nginx.conf okunamadı');
  expect(alert).toHaveTextContent('Kök klasörü kontrol et');
  expect(screen.queryByText('Yükleniyor…')).not.toBeInTheDocument();
  failing = false;
  await userEvent.click(screen.getByRole('button', { name: 'Tekrar dene' }));
  expect(await screen.findByLabelText('worker_processes')).toHaveValue(2);
  expect(screen.queryByRole('alert')).not.toBeInTheDocument();
});

test('the retry button reloads the config and the services list', async () => {
  let failing = true;
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'services_list') return [nginxStatus];
    if (cmd === 'nginx_get_config')
      return failing ? Promise.reject({ kind: 'io', message: 'nginx.conf okunamadı' }) : view;
    return undefined;
  });
  render(<NginxPage />);
  await screen.findByRole('alert');
  failing = false;
  calls.length = 0;

  await userEvent.click(screen.getByRole('button', { name: 'Tekrar dene' }));

  // A first load that failed usually means the whole backend was busy, so the status card is
  // just as stale as the config — both are asked for again.
  await waitFor(() => expect(calls.some(([c]) => c === 'nginx_get_config')).toBe(true));
  await waitFor(() => expect(calls.some(([c]) => c === 'services_list')).toBe(true));
});

test('a saved-but-not-applied result shows the not-applied wording', async () => {
  mock({
    nginx_save_settings: () => ({
      view,
      output: '',
      reloaded: false,
      reloadError: {
        kind: 'configInvalid',
        message: 'Nginx yapılandırması geçersiz',
        hint: 'Çıktıdaki satırı düzelt',
        details: 'nginx: [emerg] invalid number of worker processes',
      },
    }),
  });
  render(
    <>
      <NginxPage />
      <ToastHost />
    </>,
  );
  const workers = await screen.findByLabelText('worker_processes');
  await userEvent.clear(workers);
  await userEvent.type(workers, '4');
  await userEvent.click(screen.getByRole('button', { name: 'Ayarları kaydet' }));

  expect(await screen.findByText('Nginx ayarları kaydedildi ama uygulanamadı')).toBeInTheDocument();
  expect(screen.queryByText('Nginx kaydedildi ama yeniden yüklenemedi')).toBeNull();
});

test('the phpMyAdmin upload limit is editable and saved with the settings', async () => {
  const calls = mock({
    nginx_save_settings: (args) => ({
      view: { ...view, settings: (args as { settings: NginxConfigView['settings'] }).settings },
      output: 'syntax is ok',
      reloaded: true,
      reloadError: null,
    }),
  });
  render(<NginxPage />);
  const field = await screen.findByLabelText('phpMyAdmin client_max_body_size');
  expect(field).toHaveValue('256m');
  await userEvent.clear(field);
  await userEvent.type(field, '1g');
  await userEvent.click(screen.getByRole('button', { name: 'Ayarları kaydet' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'nginx_save_settings')).toBe(true));
  const [, args] = calls.find(([c]) => c === 'nginx_save_settings') as [
    string,
    { settings: NginxConfigView['settings'] },
  ];
  expect(args.settings.phpMyAdminClientMaxBodySize).toBe('1g');
});
