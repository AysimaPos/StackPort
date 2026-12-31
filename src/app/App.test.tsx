import { render, screen, waitFor } from '@testing-library/react';
import { emit } from '@tauri-apps/api/event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { EVENTS } from '../lib/events';
import { useDoctorStore } from '../stores/doctor';
import { useSettingsStore } from '../stores/settings';
import { useSetupStore } from '../stores/setup';
import { useSitesStore } from '../stores/sites';
import { useToasts } from '../stores/toasts';
import { App } from './App';

const setupState = {
  completed: true,
  packages: 'done',
  dns: 'done',
  ssl: 'done',
  path: 'done',
  autostart: 'done',
};

/** The handful of commands `App` and the Dashboard fire on mount. */
const reply = (cmd: string, language: 'tr' | 'en'): unknown => {
  switch (cmd) {
    case 'setup_get_state':
      return {
        configured: true,
        rootPath: '/Applications/StackPort',
        defaultRoot: '/Applications/StackPort',
        setup: setupState,
        language,
      };
    case 'settings_get':
      return {
        version: 1,
        language,
        theme: 'system',
        windowMode: 'maximized',
        startHidden: false,
        loginItem: false,
        ports: { http: 80, https: 443, mysql: 3306, dns: 35353 },
        tlds: ['test'],
        defaultPhp: null,
        pathIntegration: true,
        services: {},
        mysql: { activeVersion: null, rootPassword: '' },
        restartPolicy: { enabled: true, maxRestarts: 5, windowSeconds: 60 },
        nginx: { workerProcesses: 2, clientMaxBodySize: '256m', phpMyAdminClientMaxBodySize: '256m', gzip: true, keepaliveTimeout: 65 },
        ssl: { firefoxEnterpriseEnabledByUs: false },
        setup: setupState,
      };
    case 'packages_catalog':
      return [];
    case 'system_info':
      return {
        osVersion: '27.3.1',
        arch: 'aarch64',
        cltInstalled: true,
        diskFreeBytes: 100_000_000_000,
        rootPath: '/Applications/StackPort',
        appVersion: '0.1.0',
      };
    case 'jobs_list':
      return [];
    case 'services_list':
      return [];
    default:
      return undefined;
  }
};

test('applies the loaded language synchronously, before children render English strings', async () => {
  mockIPC((cmd) => reply(cmd, 'en'));

  render(<App />);

  // The Dashboard nav link and the Dashboard page heading both render the text
  // "Dashboard" in English, so a plain findByText('Dashboard') is ambiguous
  // (Testing Library throws on multiple matches); the heading role scopes the
  // assertion to the page title, which is what's under test here.
  expect(await screen.findByRole('heading', { name: 'Dashboard' })).toBeInTheDocument();
  expect(screen.queryByText('Panel')).not.toBeInTheDocument();
  // screen readers and `lang`-aware CSS need the document to follow the UI language
  expect(document.documentElement.lang).toBe('en');
});

test('an English start shows no Turkish while the settings are still on their way', async () => {
  useSettingsStore.setState({ config: null });
  useSetupStore.setState({ info: null });
  mockIPC((cmd) => (cmd === 'settings_get' ? new Promise(() => undefined) : reply(cmd, 'en')));

  render(<App />);

  expect(screen.queryByText('Yükleniyor…')).not.toBeInTheDocument();
  expect(await screen.findByRole('heading', { name: 'Dashboard' })).toBeInTheDocument();
});

test('a language change fetches what the backend had worded in the old one', async () => {
  let language: 'tr' | 'en' = 'tr';
  const calls: string[] = [];
  mockIPC(
    (cmd) => {
      calls.push(cmd);
      return reply(cmd, language);
    },
    { shouldMockEvents: true },
  );
  render(<App />);
  expect(await screen.findByRole('heading', { name: 'Panel' })).toBeInTheDocument();
  const counts = { ok: 1, info: 0, warn: 0, error: 0 };
  useDoctorStore.setState({ report: { findings: [], counts, checkedAt: '2026-12-31T10:00:00+03:00' } });
  useSitesStore.setState({ reports: { a: { siteId: 'a', findings: [] } as never } });

  calls.length = 0;
  language = 'en';
  await emit(EVENTS.settingsChanged, {});

  expect(await screen.findByRole('heading', { name: 'Dashboard' })).toBeInTheDocument();
  await waitFor(() =>
    expect(calls).toEqual(expect.arrayContaining(['services_list', 'jobs_list', 'doctor_run'])),
  );
  expect(useSitesStore.getState().reports).toEqual({});
});

test('re-reads the service list when a package is installed or removed', async () => {
  const calls: string[] = [];
  mockIPC(
    (cmd) => {
      calls.push(cmd);
      return reply(cmd, 'tr');
    },
    { shouldMockEvents: true },
  );

  render(<App />);
  expect(await screen.findByRole('heading', { name: 'Panel' })).toBeInTheDocument();
  await waitFor(() => expect(calls).toContain('services_list'));

  // Installing or removing a package adds or drops supervisor slots. Nothing announces that
  // per service, so without this the list stays stale until the page is mounted again.
  calls.length = 0;
  await emit(EVENTS.packagesChanged, {});

  await waitFor(() => expect(calls).toContain('services_list'));
  // The background check announces a new list the same way: the sidebar's count, the package
  // cards and the catalog's date all have to follow, whichever page is open.
  await waitFor(() =>
    expect(calls).toEqual(expect.arrayContaining(['packages_catalog', 'packages_catalog_info'])),
  );
});

// Task 8's `boot_services` reports a failed autostart, a failed `configure_all` and a failed DNS
// start as `app:error` events — nobody reads the log file, so they have to become toasts.
test('a boot failure the backend announces becomes a toast', async () => {
  useToasts.setState({ toasts: [] });
  mockIPC((cmd) => reply(cmd, 'tr'), { shouldMockEvents: true });

  render(<App />);
  expect(await screen.findByRole('heading', { name: 'Panel' })).toBeInTheDocument();

  await emit(EVENTS.appError, {
    kind: 'portInUse',
    message: '80 portu dolu',
    hint: 'Başka bir uygulama dinliyor',
    details: 'nginx: bind() to 0.0.0.0:80 failed',
  });

  await waitFor(() => expect(useToasts.getState().toasts).toHaveLength(1));
  expect(useToasts.getState().toasts[0]).toMatchObject({
    tone: 'danger',
    title: '80 portu dolu',
    body: 'Başka bir uygulama dinliyor',
  });
});

test('an app-level error is rendered with the tone its kind implies', async () => {
  useToasts.setState({ toasts: [] });
  mockIPC((cmd) => reply(cmd, 'tr'), { shouldMockEvents: true });

  render(<App />);
  expect(await screen.findByRole('heading', { name: 'Panel' })).toBeInTheDocument();

  // A declined administrator prompt is an expected, user-initiated outcome — a red banner for it
  // is a lie about severity.
  await emit(EVENTS.appError, {
    kind: 'adminCancelled',
    message: 'Yönetici izni verilmedi',
    hint: 'Çözümleyici yazılamadı',
  });

  await waitFor(() => expect(useToasts.getState().toasts).toHaveLength(1));
  expect(useToasts.getState().toasts[0]).toMatchObject({
    tone: 'warn',
    title: 'Yönetici izni verilmedi',
  });
});
