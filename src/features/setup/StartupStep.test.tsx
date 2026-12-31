import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { ToastHost } from '../../components/Toast/ToastHost';
import { usePackagesStore } from '../../stores/packages';
import { useServicesStore } from '../../stores/services';
import { useSettingsStore } from '../../stores/settings';
import { useSetupStore } from '../../stores/setup';
import { useToasts } from '../../stores/toasts';
import type { AppConfig, ServiceStatus, SettingsView, SetupInfo } from '../../types';
import { DoneStep } from './DoneStep';
import { SetupWizard } from './SetupWizard';
import { StartupStep } from './StartupStep';

const config: AppConfig = {
  version: 1,
  language: 'tr',
  theme: 'system',
  windowMode: 'maximized',
  startHidden: false,
  loginItem: false,
  ports: { http: 80, https: 443, mysql: 3306, dns: 35353 },
  tlds: ['test'],
  defaultPhp: '8.4',
  pathIntegration: false,
  services: {},
  mysql: { activeVersion: null, rootPassword: '' },
  restartPolicy: { enabled: true, maxRestarts: 5, windowSeconds: 60 },
  nginx: { workerProcesses: 2, clientMaxBodySize: '256m', phpMyAdminClientMaxBodySize: '256m', gzip: true, keepaliveTimeout: 65 },
  ssl: { firefoxEnterpriseEnabledByUs: false },
  seenSeries: null,
  setup: {
    completed: false,
    packages: 'pending',
    dns: 'done',
    ssl: 'done',
    path: 'pending',
    autostart: 'pending',
  },
};

const view: SettingsView = {
  config,
  rootPath: '/Applications/StackPort',
  wwwPath: '/Applications/StackPort/www',
  appVersion: '0.1.0',
  hasRootPassword: false,
  loginItem: { supported: true, enabled: false, reason: null },
  pathIntegration: [{ path: '/Users/x/.zshrc', exists: true, state: { state: 'missing' } }],
  phpSeries: ['8.4'],
  packages: [],
  restartRequired: false,
};

const service = (id: string, name: string, autostart: boolean): ServiceStatus => ({
  id,
  name,
  kind: id,
  version: null,
  state: 'stopped',
  pid: null,
  startedAt: null,
  message: null,
  error: null,
  autostart,
  endpoint: null,
  restarts: 0,
  supportsReload: false,
});

const setupInfo: SetupInfo = {
  configured: true,
  rootPath: '/Applications/StackPort',
  defaultRoot: '/Applications/StackPort',
  language: 'tr',
  setup: {
    completed: false,
    packages: 'pending',
    dns: 'done',
    ssl: 'done',
    path: 'pending',
    autostart: 'pending',
  },
};

type Handler = (args: unknown) => unknown;
function mock(handlers: Record<string, Handler> = {}, current: SettingsView = view) {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd in handlers) return handlers[cmd]?.(args);
    if (cmd === 'settings_view') return current;
    if (cmd === 'services_list')
      return [service('php-8.4', 'PHP 8.4', true), service('nginx', 'Nginx', false)];
    return undefined;
  });
  return calls;
}

beforeEach(() => {
  useSettingsStore.setState({
    config: null,
    view: null,
    saving: false,
    pending: [],
    uninstallResults: [],
  });
  useServicesStore.setState({ byId: {}, order: [], busy: {} });
  useSetupStore.setState({ info: setupInfo });
  usePackagesStore.setState({ catalog: [], loading: false });
  useToasts.setState({ toasts: [] });
});

test('lists every service with its autostart state and toggles one', async () => {
  const calls = mock({ services_set_autostart: () => service('nginx', 'Nginx', true) });
  render(<StartupStep onNext={vi.fn()} />);
  const nginx = await screen.findByLabelText('Nginx');
  expect(nginx).not.toBeChecked();
  expect(screen.getByLabelText('PHP 8.4')).toBeChecked();
  await userEvent.click(nginx);
  await waitFor(() =>
    expect(calls.filter(([c]) => c === 'services_set_autostart')).toEqual([
      ['services_set_autostart', { id: 'nginx', enabled: true }],
    ]),
  );
  await waitFor(() => expect(screen.getByLabelText('Nginx')).toBeChecked());
});

test('the login item switch is disabled with its reason when it is not supported', async () => {
  const reason = 'Geliştirme derlemesinde açılışta başlatma kaydı yazılmaz.';
  mock({}, { ...view, loginItem: { supported: false, enabled: false, reason } });
  render(<StartupStep onNext={vi.fn()} />);
  expect(await screen.findByLabelText('Bilgisayar açılışında başlat')).toBeDisabled();
  expect(screen.getByText(reason)).toBeInTheDocument();
});

test('turning the login item on sends settings_set_login_item', async () => {
  const calls = mock({
    settings_set_login_item: () => ({ ...view, loginItem: { supported: true, enabled: true, reason: null } }),
  });
  render(<StartupStep onNext={vi.fn()} />);
  await userEvent.click(await screen.findByLabelText('Bilgisayar açılışında başlat'));
  await waitFor(() =>
    expect(calls.filter(([c]) => c === 'settings_set_login_item')).toEqual([
      ['settings_set_login_item', { enabled: true }],
    ]),
  );
});

test('Devam skips the step and moves on', async () => {
  const calls = mock({ setup_skip_step: () => setupInfo });
  const onNext = vi.fn();
  render(<StartupStep onNext={onNext} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Devam' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'setup_skip_step')).toBe(true));
  expect(calls.filter(([c]) => c === 'setup_skip_step')).toEqual([
    ['setup_skip_step', { step: 'autostart' }],
  ]);
  expect(onNext).toHaveBeenCalledTimes(1);
});

test('Devam skips nothing once the login item has already answered the step', async () => {
  useSetupStore.setState({ info: { ...setupInfo, setup: { ...setupInfo.setup!, autostart: 'done' } } });
  const calls = mock();
  const onNext = vi.fn();
  render(<StartupStep onNext={onNext} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Devam' }));
  expect(calls.some(([c]) => c === 'setup_skip_step')).toBe(false);
  expect(onNext).toHaveBeenCalledTimes(1);
});

test('the wizard lists five steps and resumes at the startup one', async () => {
  mock();
  render(<SetupWizard />);
  const steps = within(screen.getByRole('list', { name: 'StackPort kurulumu' })).getAllByRole('listitem');
  expect(steps.map((li) => li.textContent)).toEqual([
    'Kök klasör',
    'Sistem hazırlığı',
    'Servisleri kur',
    'Açılış ayarları',
    'Hazır',
  ]);
  expect(await screen.findByRole('button', { name: 'Devam' })).toBeInTheDocument();
  expect(screen.getByText("StackPort'un ne zaman ve neyle başlayacağını seç.")).toBeInTheDocument();
});

test('the done step hands off to the sites page with ?add=1 before it completes', async () => {
  window.location.hash = '#/';
  const calls = mock({
    setup_complete: () => ({ ...setupInfo, setup: { ...setupInfo.setup!, completed: true } }),
  });
  render(<DoneStep />);
  await userEvent.click(screen.getByRole('button', { name: 'İlk siteni ekle' }));
  // The router replaces the wizard the moment `completed` turns true, so the hash is already
  // right when the answer lands.
  expect(window.location.hash).toBe('#/sites?add=1');
  await waitFor(() => expect(calls.some(([c]) => c === 'setup_complete')).toBe(true));
});

test('the done step can finish without adding a site', async () => {
  window.location.hash = '#/';
  const calls = mock({
    setup_complete: () => ({ ...setupInfo, setup: { ...setupInfo.setup!, completed: true } }),
  });
  render(
    <>
      <DoneStep />
      <ToastHost />
    </>,
  );
  await userEvent.click(screen.getByRole('button', { name: "StackPort'u aç" }));
  await waitFor(() => expect(calls.some(([c]) => c === 'setup_complete')).toBe(true));
  expect(window.location.hash).toBe('#/');
});

test('the done step closes on the primary action and spins only the button that was clicked', async () => {
  window.location.hash = '#/';
  mock({ setup_complete: () => new Promise(() => undefined) });
  render(<DoneStep />);
  expect(screen.getAllByRole('button').map((b) => b.textContent)).toEqual([
    "StackPort'u aç",
    'İlk siteni ekle',
  ]);
  await userEvent.click(screen.getByRole('button', { name: 'İlk siteni ekle' }));
  expect(screen.getByRole('button', { name: 'İlk siteni ekle' })).toHaveAttribute('aria-busy', 'true');
  const other = screen.getByRole('button', { name: "StackPort'u aç" });
  expect(other).not.toHaveAttribute('aria-busy');
  expect(other).toBeDisabled();
});
