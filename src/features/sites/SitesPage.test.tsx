import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { emit } from '@tauri-apps/api/event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { EVENTS } from '../../lib/events';
import { useLogsStore } from '../../stores/logs';
import { useSitesStore } from '../../stores/sites';
import { useToasts } from '../../stores/toasts';
import { STALE_HINT, docs, mock, mockGoingStale, renderPage, shop, view } from './SitesPage.fixtures';
import { stubConfirm } from '../../test/confirm';

beforeEach(() => {
  useSitesStore.setState({ view: null, loading: false, saving: false, reports: {} });
  useLogsStore.setState({ sources: [], selectedId: null, text: '', nextOffset: null, truncated: false });
  useToasts.setState({ toasts: [] });
});

test('renders a card per site with its badges and project path', async () => {
  mock();
  renderPage();
  expect(await screen.findByText('Shop')).toBeInTheDocument();
  expect(screen.getByText('Docs')).toBeInTheDocument();
  expect(screen.getByText('Laravel')).toBeInTheDocument();
  expect(screen.getByText('Statik')).toBeInTheDocument();
  expect(screen.getByText('PHP 8.4')).toBeInTheDocument();
  expect(screen.getByText('SSL')).toBeInTheDocument();
  expect(screen.getByText('SSL yok')).toBeInTheDocument();
  expect(screen.getByText('HTTPS zorunlu')).toBeInTheDocument();
  expect(screen.getByText('Sertifika: 380 gün')).toBeInTheDocument();
  expect(screen.getByText('/projects/shop')).toBeInTheDocument();
  expect(screen.getByText('/projects/docs')).toBeInTheDocument();
});

test('the URL button opens the site through system_open_url', async () => {
  const calls = mock();
  renderPage();
  await userEvent.click(await screen.findByRole('button', { name: 'https://shop.test' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'system_open_url')).toBe(true));
  expect(calls.find(([c]) => c === 'system_open_url')?.[1]).toEqual({ url: 'https://shop.test' });
});

test('Finder sends the project path and Terminal resolves the site id on the backend', async () => {
  const calls = mock();
  renderPage();
  await userEvent.click((await screen.findAllByRole('button', { name: "Finder'da aç" }))[0]!);
  await waitFor(() => expect(calls.some(([c]) => c === 'system_reveal')).toBe(true));
  expect(calls.find(([c]) => c === 'system_reveal')?.[1]).toEqual({ path: '/projects/shop' });

  await userEvent.click(screen.getAllByRole('button', { name: "Terminal'de aç" })[0]!);
  await waitFor(() => expect(calls.some(([c]) => c === 'system_open_terminal')).toBe(true));
  expect(calls.find(([c]) => c === 'system_open_terminal')?.[1]).toEqual({ id: 'shop' });
});

test('the Logs button selects the site error log and navigates to /logs', async () => {
  const calls = mock();
  renderPage();
  await userEvent.click((await screen.findAllByRole('button', { name: 'Loglar' }))[0]!);
  await waitFor(() => expect(calls.some(([c]) => c === 'logs_read')).toBe(true));
  expect(calls.find(([c]) => c === 'logs_read')?.[1]).toMatchObject({ source: 'site:shop:error' });
  await waitFor(() => expect(screen.getByTestId('location')).toHaveTextContent('/logs'));
});

test('a missing folder shows the Klasör bulunamadı badge and the open button stays usable', async () => {
  mock({}, { ...view, sites: [{ ...shop, folderExists: false }, docs] });
  renderPage();
  expect(await screen.findByText('Klasör bulunamadı')).toBeInTheDocument();
  expect(screen.getAllByRole('button', { name: 'Tarayıcıda aç' })[0]).toBeEnabled();
});

test('removing asks for confirmation with the exact text and does nothing when declined', async () => {
  const calls = mock({ sites_remove: () => ({ ...view, sites: [docs] }) });
  renderPage();
  await screen.findByText('Shop');
  const confirm = stubConfirm(false);
  await userEvent.click(screen.getAllByRole('button', { name: 'Sil' })[0]!);
  expect(confirm).toHaveBeenCalledWith(
    'shop.test silinsin mi? Proje klasörüne dokunulmaz; yalnızca vhost, sertifika ve kayıt silinir.',
  );
  expect(calls.some(([c]) => c === 'sites_remove')).toBe(false);
});

test('removing invokes sites_remove and shows the removed toast when confirmed', async () => {
  const calls = mock({ sites_remove: () => ({ ...view, sites: [docs] }) });
  renderPage();
  await screen.findByText('Shop');
  stubConfirm(true);
  await userEvent.click(screen.getAllByRole('button', { name: 'Sil' })[0]!);
  await waitFor(() => expect(calls.some(([c]) => c === 'sites_remove')).toBe(true));
  expect(calls.find(([c]) => c === 'sites_remove')?.[1]).toEqual({ id: 'shop' });
  expect(await screen.findByText('shop.test silindi')).toBeInTheDocument();
});

test('a sites:changed event reloads the list', async () => {
  const calls = mock();
  renderPage();
  await screen.findByText('Shop');
  await waitFor(() => expect(calls.filter(([c]) => c === 'sites_list').length).toBeGreaterThanOrEqual(1));
  const before = calls.filter(([c]) => c === 'sites_list').length;
  await emit(EVENTS.sitesChanged, {});
  await waitFor(() => expect(calls.filter(([c]) => c === 'sites_list').length).toBeGreaterThan(before));
});

test('an empty list shows the empty state and its add button', async () => {
  mock({}, { ...view, sites: [] });
  renderPage();
  expect(await screen.findByText('Henüz site yok')).toBeInTheDocument();
  expect(
    screen.getByText(
      'Bir Laravel, PHP ya da statik klasör seç; domaini, sertifikayı ve nginx ayarlarını StackPort hazırlar.',
    ),
  ).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Site ekle' })).toBeEnabled();
});

test('a load failure shows the message and a retry button that calls sites_list again', async () => {
  let fail = true;
  const calls: Array<[string, unknown]> = [];
  mockIPC(
    (cmd, args) => {
      calls.push([cmd, args]);
      if (cmd === 'sites_list') {
        return fail ? Promise.reject({ kind: 'internal', message: 'Liste okunamadı' }) : view;
      }
      return undefined;
    },
    { shouldMockEvents: true },
  );
  renderPage();
  expect(await screen.findByText('Liste okunamadı')).toBeInTheDocument();
  expect(screen.getByText('Bilgiler yüklenemedi')).toBeInTheDocument();
  const before = calls.filter(([c]) => c === 'sites_list').length;
  fail = false;
  await userEvent.click(screen.getByRole('button', { name: 'Tekrar dene' }));
  await waitFor(() => expect(calls.filter(([c]) => c === 'sites_list').length).toBeGreaterThan(before));
  expect(await screen.findByText('Shop')).toBeInTheDocument();
});

test('a broken sites.json shows the load error instead of the empty state and disables adding', async () => {
  const hint =
    'config/sites.json 2. satırdaki domain alanını düzelt ya da backups/config/sites klasöründen geri yükle.';
  mockIPC(
    (cmd) => {
      if (cmd === 'sites_list') {
        return Promise.reject({ kind: 'configInvalid', message: 'sites.json okunamadı', hint });
      }
      return undefined;
    },
    { shouldMockEvents: true },
  );
  renderPage();
  expect(await screen.findByText('sites.json okunamadı')).toBeInTheDocument();
  expect(screen.getByText(hint)).toBeInTheDocument();
  expect(screen.queryByText('Henüz site yok')).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Site ekle' })).toBeDisabled();
});

test('a reload that fails over a loaded list keeps adding disabled', async () => {
  let fail = false;
  mockIPC(
    (cmd) => {
      if (cmd === 'sites_list') {
        return fail ? Promise.reject({ kind: 'configInvalid', message: 'sites.json okunamadı' }) : view;
      }
      return undefined;
    },
    { shouldMockEvents: true },
  );
  renderPage();
  await screen.findByText('Shop');
  expect(screen.getByRole('button', { name: 'Site ekle' })).toBeEnabled();
  fail = true;
  await emit(EVENTS.sitesChanged, {});
  expect(await screen.findByText('sites.json okunamadı')).toBeInTheDocument();
  await waitFor(() => expect(screen.getByRole('button', { name: 'Site ekle' })).toBeDisabled());
});

test('a reload that fails over a loaded list disables editing, removing, logs and the doctor on the stale cards', async () => {
  const { calls, state } = mockGoingStale();
  renderPage();
  await screen.findByText('Shop');
  state.fail = true;
  await emit(EVENTS.sitesChanged, {});
  expect(await screen.findByText('sites.json okunamadı')).toBeInTheDocument();
  expect(screen.getByText(STALE_HINT)).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Tekrar dene' })).toBeInTheDocument();
  const edit = screen.getAllByRole('button', { name: 'Düzenle' })[0]!;
  const remove = screen.getAllByRole('button', { name: 'Sil' })[0]!;
  await waitFor(() => expect(edit).toBeDisabled());
  expect(remove).toBeDisabled();
  const confirm = stubConfirm(true);
  await userEvent.click(edit);
  await userEvent.click(remove);
  expect(screen.queryByText('Siteyi düzenle')).not.toBeInTheDocument();
  expect(confirm).not.toHaveBeenCalled();
  expect(calls.some(([c]) => c === 'sites_remove')).toBe(false);
  // Opening the site, Finder and Terminal read nothing from the stale list, so they still work —
  // Terminal resolves the site id on the backend and would answer with the same load error.
  expect(screen.getAllByRole('button', { name: 'Tarayıcıda aç' })[0]).toBeEnabled();
  expect(screen.getAllByRole('button', { name: "Finder'da aç" })[0]).toBeEnabled();
  expect(screen.getAllByRole('button', { name: "Terminal'de aç" })[0]).toBeEnabled();
  // Logs and the doctor both need a fresh sites.json read to resolve the site, so they go out of
  // reach exactly like Edit and Remove until the list is readable again.
  expect(screen.getAllByRole('button', { name: 'Loglar' })[0]).toBeDisabled();
  expect(screen.getAllByRole('button', { name: 'Doctor' })[0]).toBeDisabled();
});

// The wizard's "İlk siteni ekle" button lands here with `?add=1`; the page has to open the form
// itself, because it is local state the hash knows nothing about.
test('arriving with ?add=1 opens the add form once and clears the parameter', async () => {
  mock();
  renderPage('/sites?add=1');
  expect(await screen.findByRole('form', { name: 'Site ekle' })).toBeInTheDocument();
  await waitFor(() => expect(screen.getByTestId('search')).toHaveTextContent(''));
  // Closing it must not re-open it: the parameter is gone, so a re-render opens nothing.
  await userEvent.click(screen.getByRole('button', { name: 'İptal' }));
  await waitFor(() => expect(screen.queryByRole('form', { name: 'Site ekle' })).not.toBeInTheDocument());
});

test('?add=1 opens nothing while sites.json cannot be read', async () => {
  mockIPC(
    (cmd) => {
      if (cmd === 'sites_list')
        return Promise.reject({ kind: 'configInvalid', message: 'sites.json okunamadı' });
      return undefined;
    },
    { shouldMockEvents: true },
  );
  renderPage('/sites?add=1');
  expect(await screen.findByText('sites.json okunamadı')).toBeInTheDocument();
  expect(screen.queryByRole('form', { name: 'Site ekle' })).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Site ekle' })).toBeDisabled();
});
