import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { ToastHost } from '../../components/Toast/ToastHost';
import { useJobsStore } from '../../stores/jobs';
import { usePackagesStore } from '../../stores/packages';
import { catalogEntry, catalogVersion } from '../../stores/packages.fixtures';
import { useToasts } from '../../stores/toasts';
import type { JobUpdate } from '../../types';
import { ServicesPage } from './ServicesPage';

const node = catalogEntry({
  id: 'node',
  name: 'Node.js',
  kind: 'tool',
  newSeries: [{ series: '26', version: '26.15.1' }],
  versions: [
    catalogVersion({ version: '26.15.1' }),
    catalogVersion({ version: '24.24.0', installed: true, isDefault: true }),
  ],
});
const php = catalogEntry({
  id: 'php',
  name: 'PHP',
  newSeries: [{ series: '8.6', version: '8.6.2' }],
  versions: [
    catalogVersion({ version: '8.6.2', series: '8.6' }),
    catalogVersion({ version: '8.4.28', series: '8.4', installed: true }),
  ],
});

/** The backend forgets a series once it was dismissed, like the real one. */
function mockPage(answers: Record<string, () => unknown> = {}) {
  const calls: Array<[string, unknown]> = [];
  let catalog = [php, node];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (answers[cmd]) return answers[cmd]();
    if (cmd === 'packages_catalog') return catalog;
    if (cmd === 'packages_install') return 'job-1';
    if (cmd === 'packages_dismiss_series') {
      const { id } = args as { id: string };
      catalog = catalog.map((e) => (e.id === id ? { ...e, newSeries: [] } : e));
    }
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
const card = () => screen.findByRole('region', { name: 'Yeni seri çıktı' });

beforeEach(() => {
  useJobsStore.setState({ jobs: {}, order: [] });
  usePackagesStore.setState({ catalog: [], working: {} });
  useToasts.setState({ toasts: [] });
});

test('the card says what is new, what moving to it means, and installs it', async () => {
  const calls = mockPage();
  render(page());

  expect(within(await card()).getByText('PHP 8.6')).toBeInTheDocument();
  expect(within(await card()).getByText(/sitelerin bugünkü PHP serisinde kalır/)).toBeInTheDocument();
  expect(within(await card()).getByText(/node ve npm komutları bu seriye geçer/)).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Node.js 26.15.1 kur' }));

  await waitFor(() => expect(calls).toContainEqual(['packages_install', { id: 'node', version: '26.15.1' }]));
  const running: JobUpdate = {
    id: 'job-1',
    kind: 'install',
    title: 'Node.js 26.15.1 kuruluyor',
    status: 'running',
    progress: 0.4,
    message: 'İndiriliyor',
    error: null,
    line: null,
  };
  act(() => useJobsStore.getState().applyUpdate(running));
  expect(await within(await card()).findByText('İndiriliyor')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Node.js 26 duyurusunu geç' })).toBeDisabled();
  act(() => useJobsStore.getState().applyUpdate({ ...running, status: 'succeeded', progress: 1 }));
  expect(await screen.findByText('Node.js 26.15.1 kuruldu')).toBeInTheDocument();
});

test('a dismissed series leaves the card and stays in the list of versions', async () => {
  const calls = mockPage();
  render(page());
  await userEvent.click(within(await card()).getByRole('button', { name: 'Node.js 26 duyurusunu geç' }));

  await waitFor(() => expect(screen.queryByText('Node.js 26')).not.toBeInTheDocument());
  expect(calls).toContainEqual(['packages_dismiss_series', { id: 'node', series: '26' }]);
  expect(screen.getByText('PHP 8.6')).toBeInTheDocument();
  expect(screen.getByText('26.15.1')).toBeInTheDocument();

  await userEvent.click(screen.getByRole('button', { name: 'PHP 8.6 duyurusunu geç' }));
  await waitFor(() =>
    expect(screen.queryByRole('region', { name: 'Yeni seri çıktı' })).not.toBeInTheDocument(),
  );
});

test('a dismissal that could not be saved is reported and the series stays', async () => {
  mockPage({
    packages_dismiss_series: () => {
      throw { kind: 'io', message: 'Ayar dosyası yazılamadı' };
    },
  });
  render(page());
  await userEvent.click(within(await card()).getByRole('button', { name: 'Node.js 26 duyurusunu geç' }));
  expect(await screen.findByText('Ayar dosyası yazılamadı')).toBeInTheDocument();
  expect(screen.getByText('Node.js 26')).toBeInTheDocument();
});
