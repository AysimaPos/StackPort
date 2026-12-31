import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { usePackagesStore } from '../../stores/packages';
import { useToasts } from '../../stores/toasts';
import { ToastHost } from '../Toast/ToastHost';
import { CatalogBar } from './CatalogBar';

const URL = 'https://example.com/manifest.json';
const bundled = { source: 'bundled', fetchedAt: null, url: URL };
const remote = { source: 'remote', fetchedAt: '2026-12-31T12:00:00Z', url: URL };

beforeEach(() => {
  usePackagesStore.setState({ catalog: [], loading: false, info: null, refreshing: false });
  useToasts.setState({ toasts: [] });
});

function mockCatalog(handlers: Record<string, () => unknown>) {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'packages_catalog') return [];
    if (cmd === 'packages_catalog_info') return handlers['packages_catalog_info']?.() ?? bundled;
    if (cmd === 'packages_refresh_catalog') return handlers['packages_refresh_catalog']?.();
    return undefined;
  });
  return calls;
}

test('shows the bundled label and a refresh button on first load', async () => {
  mockCatalog({});
  render(<CatalogBar />);
  expect(await screen.findByText('Gömülü katalog')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Kataloğu yenile' })).toBeInTheDocument();
});

test('shows the remote label and fetch time when an online catalog is active', async () => {
  mockCatalog({ packages_catalog_info: () => remote });
  render(<CatalogBar />);
  expect(await screen.findByText('Çevrimiçi katalog')).toBeInTheDocument();
  expect(screen.getByText(/^Güncellendi: /)).toBeInTheDocument();
});

test('clicking refresh fetches the online catalog and reports success', async () => {
  const calls = mockCatalog({ packages_refresh_catalog: () => ({ ...remote, updated: true }) });
  render(
    <>
      <CatalogBar />
      <ToastHost />
    </>,
  );
  await screen.findByText('Gömülü katalog');
  await userEvent.click(screen.getByRole('button', { name: 'Kataloğu yenile' }));

  expect(await screen.findByText('Katalog güncellendi')).toBeInTheDocument();
  expect(calls.some(([cmd]) => cmd === 'packages_refresh_catalog')).toBe(true);
  expect(await screen.findByText('Çevrimiçi katalog')).toBeInTheDocument();
});

test('a failed refresh reports the error and keeps the current status visible', async () => {
  mockCatalog({
    packages_refresh_catalog: () => {
      throw {
        kind: 'downloadFailed',
        message: 'Katalog sunucusuna ulaşılamadı',
        hint: 'İnternet bağlantını kontrol et',
      };
    },
  });
  render(
    <>
      <CatalogBar />
      <ToastHost />
    </>,
  );
  await screen.findByText('Gömülü katalog');
  await userEvent.click(screen.getByRole('button', { name: 'Kataloğu yenile' }));

  expect(await screen.findByText('Katalog sunucusuna ulaşılamadı')).toBeInTheDocument();
  expect(screen.getByText('Gömülü katalog')).toBeInTheDocument();
  await waitFor(() => expect(screen.getByRole('button', { name: 'Kataloğu yenile' })).toBeEnabled());
});

test('a refresh that finds nothing newer says so instead of announcing new versions', async () => {
  mockCatalog({ packages_refresh_catalog: () => ({ ...bundled, updated: false }) });
  render(
    <>
      <CatalogBar />
      <ToastHost />
    </>,
  );
  await screen.findByText('Gömülü katalog');
  await userEvent.click(screen.getByRole('button', { name: 'Kataloğu yenile' }));

  expect(await screen.findByText('Katalog zaten güncel')).toBeInTheDocument();
  expect(screen.queryByText('Katalog güncellendi')).toBeNull();
});
