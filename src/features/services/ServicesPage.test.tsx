import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { ToastHost } from '../../components/Toast/ToastHost';
import { useJobsStore } from '../../stores/jobs';
import { useServicesStore } from '../../stores/services';
import { useToasts } from '../../stores/toasts';
import type { JobInfo, ServiceStatus } from '../../types';
import { ServicesPage } from './ServicesPage';

const catalog = [
  {
    id: 'php',
    name: 'PHP',
    kind: 'runtime',
    updates: [], newSeries: [],
    versions: [
      { version: '8.4.24', series: '8.4', isDefault: true, lts: false, installed: false, path: null },
    ],
  },
];

const finishedJob = (over: Partial<JobInfo>): JobInfo => ({
  id: 'job-1',
  kind: 'install',
  title: 'PHP 8.4.24 kuruluyor',
  status: 'succeeded',
  progress: 1,
  message: null,
  error: null,
  startedAt: '2026-09-16T10:00:00+03:00',
  finishedAt: '2026-09-16T10:01:00+03:00',
  log: [],
  ...over,
});

/** The install command hands back a job id; `jobs_list` is what `waitForJob` settles on. */
function mockInstallEndingWith(job: JobInfo) {
  mockIPC((cmd) => {
    switch (cmd) {
      case 'packages_catalog':
        return catalog;
      case 'packages_install':
        return job.id;
      case 'jobs_list':
        return [job];
      case 'services_list':
        return [];
      default:
        return undefined;
    }
  });
}

async function clickInstall() {
  render(
    <>
      <ServicesPage />
      <ToastHost />
    </>,
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Kur' }));
}

beforeEach(() => {
  useJobsStore.setState({ jobs: {}, order: [] });
  useServicesStore.setState({ byId: {}, order: [], busy: {} });
  useToasts.setState({ toasts: [] });
});

test('a succeeded install job is reported as done', async () => {
  mockInstallEndingWith(finishedJob({}));
  await clickInstall();
  expect(await screen.findByText('PHP 8.4.24 kuruldu')).toBeInTheDocument();
});

test('a failed install job raises the error with its hint and details', async () => {
  mockInstallEndingWith(
    finishedJob({
      status: 'failed',
      message: 'Dosya doğrulaması başarısız: php.tar.gz',
      error: {
        kind: 'checksumMismatch',
        message: 'Dosya doğrulaması başarısız: php.tar.gz',
        hint: 'Manifest güncellenmeli',
        details: 'beklenen abc, bulunan def',
      },
    }),
  );
  await clickInstall();
  expect(await screen.findByText('Dosya doğrulaması başarısız: php.tar.gz')).toBeInTheDocument();
  expect(screen.getByText('İpucu: Manifest güncellenmeli')).toBeInTheDocument();
  expect(screen.getByText('beklenen abc, bulunan def')).toBeInTheDocument();
  expect(screen.queryByText('PHP 8.4.24 kuruldu')).not.toBeInTheDocument();
});

const svc = (id: string, name: string, state: ServiceStatus['state']): ServiceStatus => ({
  id,
  name,
  kind: 'nginx',
  version: null,
  state,
  pid: null,
  startedAt: null,
  message: null,
  error: null,
  autostart: false,
  endpoint: null,
  restarts: 0,
  supportsReload: true,
});

/** `packages_catalog` and `services_list` are what the page fires on mount; the rest is per test. */
function mockPage(handlers: Record<string, (args: unknown) => unknown>, services: ServiceStatus[] = []) {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'packages_catalog') return handlers['packages_catalog']?.(args) ?? [];
    if (cmd === 'services_list') return handlers['services_list']?.(args) ?? services;
    return handlers[cmd]?.(args);
  });
  return calls;
}

test('restarting shows the restarted toast, not the started one', async () => {
  const nginx = svc('nginx', 'Nginx 1.30.5', 'running');
  mockPage({ services_restart: () => nginx }, [nginx]);
  render(
    <>
      <ServicesPage />
      <ToastHost />
    </>,
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Yeniden başlat' }));
  // ui-spec §7: the same action keeps the same name from button to toast.
  expect(await screen.findByText('Nginx 1.30.5 yeniden başlatıldı')).toBeInTheDocument();
  expect(screen.queryByText('Nginx 1.30.5 başlatıldı')).not.toBeInTheDocument();
});

test('start-all is disabled while stop-all is running and neither can be double-fired', async () => {
  let resolveStart: (v: ServiceStatus[]) => void = () => undefined;
  const calls = mockPage({
    services_start_all: () =>
      new Promise<ServiceStatus[]>((r) => {
        resolveStart = r;
      }),
  });
  render(<ServicesPage />);
  const startAll = await screen.findByRole('button', { name: 'Tümünü başlat' });
  await userEvent.click(startAll);
  expect(screen.getByRole('button', { name: 'Tümünü durdur' })).toBeDisabled();
  await userEvent.click(startAll);
  expect(calls.filter(([c]) => c === 'services_start_all')).toHaveLength(1);
  resolveStart([]);
  await waitFor(() => expect(screen.getByRole('button', { name: 'Tümünü durdur' })).toBeEnabled());
});

test('a status event that arrives during a refresh is not overwritten by the older list', async () => {
  let resolveList: (v: ServiceStatus[]) => void = () => undefined;
  mockPage({
    services_list: () =>
      new Promise<ServiceStatus[]>((r) => {
        resolveList = r;
      }),
  });
  render(<ServicesPage />);
  // The push lands while `services_list` is still in flight: its snapshot is the older one.
  act(() => useServicesStore.getState().apply(svc('nginx', 'Nginx 1.30.5', 'running')));
  resolveList([
    svc('nginx', 'Nginx 1.30.5', 'stopped'),
    svc('php-8.4', 'PHP-FPM 8.4', 'running'),
    svc('mysql-8.4', 'MySQL 8.4', 'stopped'),
    svc('phpmyadmin', 'phpMyAdmin', 'stopped'),
  ]);
  await act(async () => {
    await new Promise((r) => setTimeout(r, 0));
  });
  // The push wins for its own id — and the rest of the snapshot still lands, so the page shows
  // four cards rather than the one id that happened to push an event.
  expect(within(screen.getByLabelText('Nginx 1.30.5')).getByText('Çalışıyor')).toBeInTheDocument();
  expect(screen.getByLabelText('PHP-FPM 8.4')).toBeInTheDocument();
  expect(screen.getByLabelText('MySQL 8.4')).toBeInTheDocument();
  expect(screen.getByLabelText('phpMyAdmin')).toBeInTheDocument();
});

test('an uninstall refused while another service operation runs is an ordinary error toast', async () => {
  mockPage({
    packages_catalog: () => [
      {
        id: 'php',
        name: 'PHP',
        kind: 'runtime',
        updates: [], newSeries: [],
        versions: [
          { version: '8.4.24', series: '8.4', isDefault: true, lts: false, installed: true, path: '/x' },
        ],
      },
    ],
    packages_uninstall: () =>
      Promise.reject({ kind: 'conflict', message: 'Şu anda başka bir servis işlemi sürüyor' }),
  });
  render(
    <>
      <ServicesPage />
      <ToastHost />
    </>,
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Kaldır' }));
  await userEvent.click(screen.getByRole('button', { name: 'Onayla' }));
  expect(await screen.findByText('Şu anda başka bir servis işlemi sürüyor')).toBeInTheDocument();
});

test('a cancelled install is a notice, not a red failure', async () => {
  mockInstallEndingWith(finishedJob({ status: 'cancelled', message: 'İş iptal edildi' }));
  await clickInstall();

  // The user cancelled it: the same honesty rule item 12 applied to `app:error`.
  await waitFor(() => expect(useToasts.getState().toasts.length).toBeGreaterThan(1));
  expect(useToasts.getState().toasts.at(-1)).toMatchObject({ tone: 'warn', title: 'İş iptal edildi' });
});

test('the packages header carries the catalog source and refresh control', async () => {
  const calls = mockPage({
    packages_catalog_info: () => ({
      source: 'bundled',
      fetchedAt: null,
      url: 'https://example.com/manifest.json',
    }),
  });
  render(<ServicesPage />);
  expect(await screen.findByText('Gömülü katalog')).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Kataloğu yenile' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'packages_refresh_catalog')).toBe(true));
});

test('services lead the package list and tools close it, whatever the order of the catalog', async () => {
  const listed = (id: string, name: string, kind: string) => ({ id, name, kind, updates: [], newSeries: [], versions: [] });
  mockPage({
    packages_catalog: () => [
      listed('cacert', 'CA sertifika paketi', 'tool'),
      listed('phpmyadmin', 'phpMyAdmin', 'webApp'),
      listed('php', 'PHP', 'runtime'),
      listed('nginx', 'Nginx', 'runtime'),
      listed('composer', 'Composer', 'tool'),
    ],
  });
  render(<ServicesPage />);
  await screen.findByRole('region', { name: 'PHP' });
  expect(screen.getAllByRole('heading', { level: 3 }).map((h) => h.textContent)).toEqual([
    'PHP',
    'Nginx',
    'phpMyAdmin',
    'CA sertifika paketi',
    'Composer',
  ]);
});
