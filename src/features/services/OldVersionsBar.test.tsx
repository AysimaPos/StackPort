import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { ToastHost } from '../../components/Toast/ToastHost';
import { usePackagesStore } from '../../stores/packages';
import { catalogEntry, catalogVersion } from '../../stores/packages.fixtures';
import { useToasts } from '../../stores/toasts';
import type { CatalogEntry } from '../../types';
import { ServicesPage } from './ServicesPage';

const MB = 1024 * 1024;
const old = (version: string, replacedBy: string, bytes: number) =>
  catalogVersion({ version, installed: true, replacedBy, sharesData: true, bytes });
const php = catalogEntry({
  id: 'php',
  name: 'PHP',
  versions: [
    catalogVersion({ version: '8.4.29', installed: true, sharesData: true }),
    old('8.4.28', '8.4.29', 90 * MB),
  ],
});
const node = catalogEntry({
  id: 'node',
  name: 'Node.js',
  kind: 'tool',
  versions: [
    catalogVersion({ version: '26.15.1', installed: true }),
    old('24.24.0', '26.15.1', 110 * MB),
    // Listed, but not on this Mac: nothing to delete.
    catalogVersion({ version: '22.1.0', replacedBy: '26.15.1' }),
  ],
});

function mockPage(before: CatalogEntry[], remove: () => unknown = () => undefined) {
  const calls: string[] = [];
  let catalog = before;
  mockIPC((cmd) => {
    calls.push(cmd);
    if (cmd === 'packages_catalog') return catalog;
    if (cmd === 'packages_remove_replaced') {
      catalog = catalog.map((e) => ({ ...e, versions: e.versions.filter((v) => v.bytes === null) }));
      return remove();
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
const button = () => screen.findByRole('button', { name: 'Eski sürümleri sil' });

beforeEach(() => {
  usePackagesStore.setState({ catalog: [], working: {} });
  useToasts.setState({ toasts: [] });
});

test('old versions are named with their size and removed after a confirmation', async () => {
  const calls = mockPage([php, node]);
  render(page());
  expect(await screen.findByText(/2 eski sürüm duruyor \(200\.0 MB\)/)).toBeInTheDocument();

  await userEvent.click(await button());
  const dialog = await screen.findByRole('dialog', { name: 'Eski sürümleri sil' });
  expect(within(dialog).getByText('PHP 8.4.28')).toBeInTheDocument();
  expect(within(dialog).getByText('110.0 MB')).toBeInTheDocument();
  expect(within(dialog).getByText(/npm install -g/)).toBeInTheDocument();
  expect(calls).not.toContain('packages_remove_replaced');

  await userEvent.click(within(dialog).getByRole('button', { name: 'Sil' }));
  expect(await screen.findByText('Eski sürümler silindi')).toBeInTheDocument();
  await waitFor(() =>
    expect(screen.queryByRole('button', { name: 'Eski sürümleri sil' })).not.toBeInTheDocument(),
  );
});

test('cancelling removes nothing', async () => {
  const calls = mockPage([php]);
  render(page());
  await userEvent.click(await button());
  const dialog = await screen.findByRole('dialog');
  expect(within(dialog).queryByText(/npm install -g/)).not.toBeInTheDocument();
  await userEvent.click(within(dialog).getByRole('button', { name: 'İptal' }));
  expect(calls).not.toContain('packages_remove_replaced');
});

// Some may be gone although one was refused, so the list is read again either way.
test('a refused removal is reported and the list is read again', async () => {
  mockPage([php], () => {
    throw { kind: 'conflict', message: 'PHP için bir işlem sürüyor' };
  });
  render(page());
  await userEvent.click(await button());
  await userEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Sil' }));
  expect(await screen.findByText('PHP için bir işlem sürüyor')).toBeInTheDocument();
  await waitFor(() => expect(screen.queryByText('8.4.28')).not.toBeInTheDocument());
});

test('without old versions there is nothing to clean up, and during an install it waits', async () => {
  mockPage([php]);
  usePackagesStore.setState({ working: { node: { version: '26.15.1', jobId: null } } });
  render(page());
  expect(await button()).toBeDisabled();
});
