import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { ToastHost } from '../../components/Toast/ToastHost';
import { useJobsStore } from '../../stores/jobs';
import { usePackagesStore } from '../../stores/packages';
import { catalogVersion } from '../../stores/packages.fixtures';
import { useServicesStore } from '../../stores/services';
import { useToasts } from '../../stores/toasts';
import type { CatalogEntry, JobUpdate } from '../../types';
import { ServicesPage } from './ServicesPage';

const version = (v: string, series: string, installed: boolean) =>
  catalogVersion({ version: v, series, installed });

/** PHP the way it looks on a release day: both installed series have a new patch. */
const php: CatalogEntry = {
  id: 'php',
  name: 'PHP',
  kind: 'runtime',
  newSeries: [],
  updates: [
    { from: '8.4.28', to: '8.4.29', series: '8.4' },
    { from: '8.3.37', to: '8.3.38', series: '8.3' },
  ],
  versions: [
    version('8.5.14', '8.5', false),
    version('8.4.29', '8.4', false),
    version('8.3.38', '8.3', false),
    version('8.4.28', '8.4', true),
    version('8.3.37', '8.3', true),
  ],
};
const node: CatalogEntry = {
  id: 'node',
  name: 'Node.js',
  kind: 'tool',
  updates: [],
  newSeries: [],
  versions: [version('24.24.0', '24', true)],
};

const job = (over: Partial<JobUpdate>): JobUpdate => ({
  id: 'job-1',
  kind: 'update',
  title: 'PHP 8.4.29 sürümüne güncelleniyor',
  status: 'running',
  progress: 0.4,
  message: 'İndiriliyor',
  error: null,
  line: null,
  ...over,
});

function mockPage(catalog: CatalogEntry[] = [php, node]) {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'packages_catalog') return catalog;
    if (cmd === 'packages_update') return 'job-1';
    if (cmd === 'services_list' || cmd === 'jobs_list') return [];
    return undefined;
  });
  return calls;
}

const page = () => (
  <>
    <ServicesPage />
    <ToastHost />
  </>
);
const updateButton = (name: string) => screen.findByRole('button', { name });

beforeEach(() => {
  useJobsStore.setState({ jobs: {}, order: [] });
  usePackagesStore.setState({ catalog: [], working: {} });
  useServicesStore.setState({ byId: {}, order: [], busy: {} });
  useToasts.setState({ toasts: [] });
});

test('the updates card says what moves where, and one click updates it', async () => {
  const calls = mockPage();
  render(page());

  const card = await screen.findByRole('region', { name: 'Güncelleme var' });
  expect(within(card).getByText('8.4.28 → 8.4.29')).toBeInTheDocument();
  expect(within(card).getByText('8.3.37 → 8.3.38')).toBeInTheDocument();
  await userEvent.click(await updateButton('PHP 8.4.29 sürümüne güncelle'));

  await waitFor(() => expect(calls).toContainEqual(['packages_update', { id: 'php', version: '8.4.29' }]));
  act(() => useJobsStore.getState().applyUpdate(job({})));
  expect(await within(card).findByText('İndiriliyor')).toBeInTheDocument();
  expect(within(card).getByRole('progressbar', { name: 'PHP 8.4.29' })).toHaveAttribute(
    'aria-valuenow',
    '40',
  );

  act(() => useJobsStore.getState().applyUpdate(job({ status: 'succeeded', progress: 1 })));
  expect(await screen.findByText('PHP 8.4.29 sürümüne güncellendi')).toBeInTheDocument();
});

test('there is no updates card when everything is current', async () => {
  mockPage([node]);
  render(page());
  await screen.findByText('24.24.0');
  expect(screen.queryByRole('region', { name: 'Güncelleme var' })).not.toBeInTheDocument();
  expect(screen.queryByText('Güncelleme var')).not.toBeInTheDocument();
});

// Installs of one package share its configuration, so the backend refuses a second one. Every PHP
// series is released on the same day: without this the second click ends in an error.
test('while one version of a package is being updated its other versions wait', async () => {
  mockPage();
  const view = render(page());
  await userEvent.click(await updateButton('PHP 8.4.29 sürümüne güncelle'));
  act(() => useJobsStore.getState().applyUpdate(job({})));

  expect(await updateButton('PHP 8.3.38 sürümüne güncelle')).toBeDisabled();
  expect(screen.getByRole('button', { name: 'Kur' })).toBeDisabled();

  // Leaving the page and coming back does not forget the running update.
  view.unmount();
  render(page());
  expect(await updateButton('PHP 8.3.38 sürümüne güncelle')).toBeDisabled();

  act(() => useJobsStore.getState().applyUpdate(job({ status: 'succeeded', progress: 1 })));
  await waitFor(() =>
    expect(screen.getByRole('button', { name: 'PHP 8.3.38 sürümüne güncelle' })).toBeEnabled(),
  );
});

test('a new version that does not start is reported with the way back', async () => {
  mockPage();
  render(page());
  await userEvent.click(await updateButton('PHP 8.4.29 sürümüne güncelle'));
  act(() =>
    useJobsStore.getState().applyUpdate(
      job({
        status: 'failed',
        error: {
          kind: 'processFailed',
          message: 'PHP 8.4.29 kuruldu ama servis yeni sürümle başlatılamadı',
          hint: 'Eski sürüme dönmek için 8.4.29 sürümünü kaldır',
          details: 'boom',
        },
      }),
    ),
  );
  expect(
    await screen.findByText('PHP 8.4.29 kuruldu ama servis yeni sürümle başlatılamadı'),
  ).toBeInTheDocument();
  expect(screen.queryByText('PHP 8.4.29 sürümüne güncellendi')).not.toBeInTheDocument();
});
