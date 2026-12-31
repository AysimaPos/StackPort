import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { emit } from '@tauri-apps/api/event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { ToastHost } from '../../components/Toast/ToastHost';
import { EVENTS, onJobUpdate } from '../../lib/events';
import { useJobsStore } from '../../stores/jobs';
import { usePackagesStore } from '../../stores/packages';
import { useToasts } from '../../stores/toasts';
import type { CatalogEntry, JobUpdate } from '../../types';
import { catalogVersion } from '../../stores/packages.fixtures';
import { PackagesStep } from './PackagesStep';

const catalog: CatalogEntry[] = [
  {
    id: 'php',
    name: 'PHP',
    kind: 'runtime',
    updates: [],
    newSeries: [],
    versions: [
      catalogVersion({ version: '8.4.28', series: '8.4', isDefault: true, lts: false, installed: false, path: null }),
      catalogVersion({ version: '8.3.37', series: '8.3', isDefault: false, lts: false, installed: false, path: null }),
    ],
  },
];

const update = (over: Partial<JobUpdate>): JobUpdate => ({
  id: 'job-1',
  kind: 'install',
  title: 'PHP 8.4.28 kuruluyor',
  status: 'running',
  progress: 0,
  message: null,
  error: null,
  line: null,
  ...over,
});

/** `packages_install` hands back a job id; everything after that arrives as `job:update`. */
function mockCatalog(entries: CatalogEntry[] = catalog) {
  const calls: Array<[string, unknown]> = [];
  mockIPC(
    (cmd, args) => {
      calls.push([cmd, args]);
      if (cmd === 'packages_catalog') return entries;
      if (cmd === 'packages_install') return 'job-1';
      if (cmd === 'jobs_list') return [];
      return undefined;
    },
    { shouldMockEvents: true },
  );
  return calls;
}

/** `App` is what subscribes the jobs store to `job:update` in the running app; the wizard only
 *  reads the store, so the test wires the same single subscription and tears it down after. The
 *  handle is cleared as well as called: a test that fails before `startInstall` would otherwise
 *  make `afterEach` unsubscribe the *previous* test's listener and leak this one into the next. */
let unlisten: () => void = () => undefined;
beforeEach(() => {
  useJobsStore.setState({ jobs: {}, order: [] });
  usePackagesStore.setState({ catalog: [], loading: false });
  useToasts.setState({ toasts: [] });
});
afterEach(() => {
  unlisten();
  unlisten = () => undefined;
});

async function startInstall(onNext: () => void) {
  const calls = mockCatalog();
  unlisten = await onJobUpdate(useJobsStore.getState().applyUpdate);
  render(
    <>
      <PackagesStep onNext={onNext} />
      <ToastHost />
    </>,
  );
  await screen.findByText('PHP 8.4.28');
  await userEvent.click(screen.getByRole('button', { name: 'Seçilenleri kur' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'packages_install')).toBe(true));
  return calls;
}

test('selecting the recommended packages and installing streams job updates into the progress', async () => {
  const onNext = vi.fn();
  await startInstall(onNext);

  await emit(EVENTS.jobUpdate, update({ progress: 0.2, message: 'İndiriliyor' }));
  const bar = await screen.findByRole('progressbar', { name: 'PHP' });
  await waitFor(() => expect(bar).toHaveAttribute('aria-valuenow', '20'));
  expect(screen.getByText('İndiriliyor')).toBeInTheDocument();

  await emit(EVENTS.jobUpdate, update({ progress: 0.8, message: 'Açılıyor' }));
  await waitFor(() =>
    expect(screen.getByRole('progressbar', { name: 'PHP' })).toHaveAttribute('aria-valuenow', '80'),
  );

  await emit(EVENTS.jobUpdate, update({ status: 'succeeded', progress: 1 }));
  await waitFor(() => expect(onNext).toHaveBeenCalled());
});

test('a failed job shows the error and leaves the step on the packages list', async () => {
  const onNext = vi.fn();
  await startInstall(onNext);

  await emit(
    EVENTS.jobUpdate,
    update({
      status: 'failed',
      message: 'Dosya doğrulaması başarısız: php.tar.gz',
      error: {
        kind: 'checksumMismatch',
        message: 'Dosya doğrulaması başarısız: php.tar.gz',
        hint: 'Manifest güncellenmeli',
      },
    }),
  );

  expect(await screen.findByText('İpucu: Manifest güncellenmeli')).toBeInTheDocument();
  expect(onNext).not.toHaveBeenCalled();
  // The wizard stays where it was, with the package still offered rather than ticked off.
  expect(screen.getByRole('checkbox')).toBeEnabled();
  expect(screen.queryByText('Kurulu')).toBeNull();
});

test('a cancelled job does not count as installed', async () => {
  const onNext = vi.fn();
  await startInstall(onNext);

  await emit(EVENTS.jobUpdate, update({ status: 'cancelled', progress: null }));

  // Cancelling is not a success, and it is not a failure either: the wizard neither advances nor
  // claims the package is there, and the user is told with a notice rather than a red banner.
  await waitFor(() => expect(screen.getByRole('button', { name: 'Seçilenleri kur' })).toBeEnabled());
  expect(useToasts.getState().toasts.at(-1)).toMatchObject({ tone: 'warn' });
  expect(onNext).not.toHaveBeenCalled();
  expect(screen.queryByText('Kurulu')).toBeNull();
  expect(screen.getByRole('checkbox')).toBeChecked();
});

test('choosing another version in the wizard installs that version', async () => {
  const onNext = vi.fn();
  const calls = mockCatalog();
  unlisten = await onJobUpdate(useJobsStore.getState().applyUpdate);
  render(<PackagesStep onNext={onNext} />);
  await screen.findByText('PHP 8.4.28');

  await userEvent.selectOptions(screen.getByRole('combobox', { name: 'PHP sürümü' }), '8.3.37');
  await userEvent.click(screen.getByRole('button', { name: 'Seçilenleri kur' }));
  await waitFor(() =>
    expect(calls.find(([c]) => c === 'packages_install')?.[1]).toEqual({
      id: 'php',
      version: '8.3.37',
    }),
  );
  await emit(EVENTS.jobUpdate, update({ status: 'succeeded', progress: 1 }));
  await waitFor(() => expect(onNext).toHaveBeenCalled());
});

test('when the default is installed the wizard offers another version to install', async () => {
  const onNext = vi.fn();
  const calls = mockCatalog([
    {
      id: 'php',
      name: 'PHP',
      kind: 'runtime',
      updates: [],
      newSeries: [],
      versions: [
        catalogVersion({ version: '8.4.28', series: '8.4', isDefault: true, lts: false, installed: true, path: '/x' }),
        catalogVersion({ version: '8.3.37', series: '8.3', isDefault: false, lts: false, installed: false, path: null }),
      ],
    },
  ]);
  unlisten = await onJobUpdate(useJobsStore.getState().applyUpdate);
  render(<PackagesStep onNext={onNext} />);
  await screen.findByText('PHP 8.4.28');

  const select = screen.getByRole('combobox', { name: 'PHP sürümü' });
  await userEvent.selectOptions(select, '8.3.37');
  const checkbox = screen.getByRole('checkbox');
  await waitFor(() => expect(checkbox).toBeChecked());
  expect(checkbox).toBeEnabled();
  expect(screen.queryByText('Kurulu')).toBeNull();

  await userEvent.click(screen.getByRole('button', { name: 'Seçilenleri kur' }));
  await waitFor(() =>
    expect(calls.find(([c]) => c === 'packages_install')?.[1]).toEqual({
      id: 'php',
      version: '8.3.37',
    }),
  );
  await emit(EVENTS.jobUpdate, update({ status: 'succeeded', progress: 1 }));
  await waitFor(() => expect(onNext).toHaveBeenCalled());
});

test('the wizard shows the catalog bar and picks up a refreshed catalog', async () => {
  const calls = mockCatalog();
  render(<PackagesStep onNext={vi.fn()} />);
  await screen.findByText('PHP 8.4.28');
  expect(screen.getByText('Gömülü katalog')).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Kataloğu yenile' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'packages_refresh_catalog')).toBe(true));
});

test('the catalog cannot be refreshed under a running install', async () => {
  // The backend looks each version up in the active catalog, so swapping it halfway through the
  // list would make the versions still to be installed unknown.
  await startInstall(vi.fn());
  await emit(EVENTS.jobUpdate, update({ progress: 0.2 }));
  expect(screen.getByRole('button', { name: 'Kataloğu yenile' })).toBeDisabled();

  await emit(EVENTS.jobUpdate, update({ status: 'cancelled', progress: null }));
  await waitFor(() => expect(screen.getByRole('button', { name: 'Kataloğu yenile' })).toBeEnabled());
});

test('nothing can be installed while the catalog is being refreshed', async () => {
  mockCatalog();
  render(<PackagesStep onNext={vi.fn()} />);
  await screen.findByText('PHP 8.4.28');
  act(() => usePackagesStore.setState({ refreshing: true }));
  expect(screen.getByRole('button', { name: 'Seçilenleri kur' })).toBeDisabled();
  act(() => usePackagesStore.setState({ refreshing: false }));
  expect(screen.getByRole('button', { name: 'Seçilenleri kur' })).toBeEnabled();
});

test('a package that is installed in an older version is shown as such and not preselected', async () => {
  mockCatalog([
    {
      id: 'php',
      name: 'PHP',
      kind: 'runtime',
      updates: [],
      newSeries: [],
      versions: [
        catalogVersion({ version: '8.4.28', series: '8.4', isDefault: true, lts: false, installed: false, path: null }),
        catalogVersion({ version: '8.4.24', series: '8.4', isDefault: false, lts: false, installed: true, path: '/x' }),
      ],
    },
  ]);
  render(<PackagesStep onNext={vi.fn()} />);

  expect(await screen.findByText('Kurulu sürüm: 8.4.24')).toBeInTheDocument();
  expect(screen.getByRole('checkbox')).not.toBeChecked();
  expect(screen.getByRole('checkbox')).toBeEnabled();
});

test('after a failure the retry skips what was already installed', async () => {
  const entry = (id: string, name: string, installed: boolean): CatalogEntry => ({
    id,
    name,
    kind: 'tool',
    updates: [],
    newSeries: [],
    versions: [catalogVersion({ version: '1.0', isDefault: true, installed })],
  });
  const installed = new Set<string>();
  const installs: string[] = [];
  mockIPC(
    (cmd, args) => {
      if (cmd === 'packages_catalog')
        return [entry('first', 'First', installed.has('first')), entry('second', 'Second', false)];
      if (cmd === 'packages_install') {
        const { id } = args as { id: string };
        installs.push(id);
        return `job-${installs.length}`;
      }
      if (cmd === 'jobs_list') return [];
      return undefined;
    },
    { shouldMockEvents: true },
  );
  unlisten = await onJobUpdate(useJobsStore.getState().applyUpdate);
  render(<PackagesStep onNext={vi.fn()} />);
  await screen.findByText('First 1.0');
  await userEvent.click(screen.getByRole('button', { name: 'Seçilenleri kur' }));
  await waitFor(() => expect(installs).toEqual(['first']));
  installed.add('first');
  await emit(EVENTS.jobUpdate, update({ id: 'job-1', status: 'succeeded', progress: 1 }));
  await waitFor(() => expect(installs).toEqual(['first', 'second']));
  await emit(EVENTS.jobUpdate, update({ id: 'job-2', status: 'failed', message: 'olmadı' }));
  expect(await screen.findByText('Kurulu')).toBeInTheDocument();

  await userEvent.click(screen.getByRole('button', { name: 'Seçilenleri kur' }));
  await waitFor(() => expect(installs).toEqual(['first', 'second', 'second']));
});

// The list inside the app is as old as the app, and MySQL takes a patch release off its server as
// soon as the next one is out: a first installation has to start from today's list.
test('opening the step fetches the newest list, and being offline is not an error', async () => {
  const calls: string[] = [];
  mockIPC((cmd) => {
    calls.push(cmd);
    if (cmd === 'packages_catalog') return catalog;
    if (cmd === 'packages_refresh_catalog')
      return Promise.reject({ kind: 'downloadFailed', message: 'Katalog sunucusuna ulaşılamadı' });
    return undefined;
  });
  render(
    <>
      <PackagesStep onNext={vi.fn()} />
      <ToastHost />
    </>,
  );
  await screen.findByText('PHP 8.4.28');
  await waitFor(() => expect(calls).toContain('packages_refresh_catalog'));
  await waitFor(() => expect(screen.getByRole('button', { name: 'Seçilenleri kur' })).toBeEnabled());
  expect(screen.queryByText('Katalog sunucusuna ulaşılamadı')).not.toBeInTheDocument();
});

test('a default that a newer installed version replaced is neither chosen nor choosable', async () => {
  mockCatalog([
    {
      ...catalog[0]!,
      versions: [
        catalogVersion({ version: '26.15.1', installed: true }),
        catalogVersion({ version: '24.24.0', isDefault: true, replacedBy: '26.15.1' }),
      ],
    },
  ]);
  render(<PackagesStep onNext={vi.fn()} />);
  expect(await screen.findByText('PHP 26.15.1')).toBeInTheDocument();
  expect(screen.getByRole('checkbox')).toBeDisabled();
  expect(screen.getByRole('option', { name: /24\.24\.0/ })).toBeDisabled();
});
