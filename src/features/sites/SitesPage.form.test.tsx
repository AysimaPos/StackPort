import { fireEvent, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { emit } from '@tauri-apps/api/event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { EVENTS } from '../../lib/events';
import { useLogsStore } from '../../stores/logs';
import { useSitesStore } from '../../stores/sites';
import { useToasts } from '../../stores/toasts';
import type { Detection, SaveResult, SitesView } from '../../types';
import { mock, mockGoingStale, renderPage, shop, view } from './SitesPage.fixtures';

beforeEach(() => {
  useSitesStore.setState({ view: null, loading: false, saving: false, reports: {} });
  useLogsStore.setState({ sources: [], selectedId: null, text: '', nextOffset: null, truncated: false });
  useToasts.setState({ toasts: [] });
});

const detection: Detection = {
  path: '/projects/shop',
  kind: 'laravel',
  publicPath: 'public',
  suggestedName: 'Shop',
  suggestedDomain: 'shop.test',
  phpConstraint: '^8.2',
  suggestedPhp: '8.4',
  hasEnv: true,
  hasEnvExample: true,
  hasVendor: true,
};

test('the Edit button opens the form filled with the site', async () => {
  mock();
  renderPage();
  await screen.findByText('Shop');
  await userEvent.click(screen.getAllByRole('button', { name: 'Düzenle' })[0]!);
  expect(await screen.findByText('Siteyi düzenle')).toBeInTheDocument();
  expect(screen.getByLabelText('Site adı')).toHaveValue('Shop');
  expect(screen.getByLabelText('Alan adı')).toHaveValue('shop.test');
  expect(screen.getByLabelText("Alias'lar")).toHaveValue('www.shop.test');
});

test('saving a new site toasts the result and closes the form', async () => {
  let listed: SitesView = { ...view, sites: [] };
  const result: SaveResult = {
    site: shop,
    report: {
      siteId: 'shop',
      findings: [
        { check: 'appKey', severity: 'warn', title: 'APP_KEY yok', detail: '', fixable: true, command: null },
      ],
      checkedAt: '2026-09-17T10:00:00Z',
    },
    nginxReloaded: true,
  };
  const calls: Array<[string, unknown]> = [];
  mockIPC(
    (cmd, args) => {
      calls.push([cmd, args]);
      if (cmd === 'sites_list') return listed;
      if (cmd === 'sites_pick_folder') return '/projects/shop';
      if (cmd === 'sites_detect') return detection;
      if (cmd === 'sites_add') {
        listed = { ...view, sites: [shop] };
        return result;
      }
      return undefined;
    },
    { shouldMockEvents: true },
  );
  renderPage();
  // The header's add button is on screen (disabled) while the list loads: wait for the loaded
  // empty state before clicking, or the click lands on the disabled one.
  await screen.findByText('Henüz site yok');
  await userEvent.click(screen.getByRole('button', { name: 'Site ekle' }));
  await userEvent.click(screen.getByRole('button', { name: 'Klasör seç…' }));
  await waitFor(() => expect(screen.getByLabelText('Alan adı')).toHaveValue('shop.test'));
  await userEvent.click(screen.getByRole('button', { name: 'Kaydet' }));
  expect(await screen.findByText('shop.test eklendi')).toBeInTheDocument();
  expect(screen.getByText('Nginx yeniden yüklendi')).toBeInTheDocument();
  expect(screen.getByText('Doctor 1 sorun buldu')).toBeInTheDocument();
  await waitFor(() => expect(screen.queryByRole('button', { name: 'Kaydet' })).not.toBeInTheDocument());
});

test('a save that fails after the site was written reloads and closes the form', async () => {
  let listed: SitesView = { ...view, sites: [] };
  mockIPC(
    (cmd) => {
      if (cmd === 'sites_list') return listed;
      if (cmd === 'sites_pick_folder') return '/projects/shop';
      if (cmd === 'sites_detect') return detection;
      if (cmd === 'sites_add') {
        // The backend wrote sites.json and only then failed to apply the nginx config.
        listed = { ...view, sites: [shop] };
        return Promise.reject({
          kind: 'internal',
          message: 'Nginx yapılandırması uygulanamadı',
          hint: 'Site kaydedildi ama yapılandırma uygulanamadı — Nginx ayarlarını kontrol et.',
        });
      }
      return undefined;
    },
    { shouldMockEvents: true },
  );
  renderPage();
  // The header's add button is on screen (disabled) while the list loads: wait for the loaded
  // empty state before clicking, or the click lands on the disabled one.
  await screen.findByText('Henüz site yok');
  await userEvent.click(screen.getByRole('button', { name: 'Site ekle' }));
  await userEvent.click(screen.getByRole('button', { name: 'Klasör seç…' }));
  await waitFor(() => expect(screen.getByLabelText('Alan adı')).toHaveValue('shop.test'));
  await userEvent.click(screen.getByRole('button', { name: 'Kaydet' }));
  expect(await screen.findByText('Nginx yapılandırması uygulanamadı')).toBeInTheDocument();
  await waitFor(() => expect(screen.queryByRole('button', { name: 'Kaydet' })).not.toBeInTheDocument());
  expect(await screen.findByText('Shop')).toBeInTheDocument();
});

test('a reload that fails while the form is open keeps what was typed and refuses to save', async () => {
  const { calls, state } = mockGoingStale();
  renderPage();
  await screen.findByText('Shop');
  await userEvent.click(screen.getAllByRole('button', { name: 'Düzenle' })[0]!);
  await screen.findByText('Siteyi düzenle');
  await userEvent.clear(screen.getByLabelText('Site adı'));
  await userEvent.type(screen.getByLabelText('Site adı'), 'Yeni ad');
  state.fail = true;
  await emit(EVENTS.sitesChanged, {});
  expect(await screen.findByText('sites.json okunamadı')).toBeInTheDocument();
  // The form stays exactly as it was: losing the typing would be worse than a refused save.
  expect(screen.getByLabelText('Site adı')).toHaveValue('Yeni ad');
  await userEvent.click(screen.getByRole('button', { name: 'Kaydet' }));
  expect(calls.some(([c]) => c === 'sites_update')).toBe(false);
  expect(screen.getByLabelText('Site adı')).toHaveValue('Yeni ad');
});

test('a save forced through while the list is stale is refused with its own message', async () => {
  const { calls, state } = mockGoingStale();
  const { container } = renderPage();
  await screen.findByText('Shop');
  await userEvent.click(screen.getAllByRole('button', { name: 'Düzenle' })[0]!);
  await screen.findByText('Siteyi düzenle');
  state.fail = true;
  await emit(EVENTS.sitesChanged, {});
  expect(await screen.findByText('sites.json okunamadı')).toBeInTheDocument();
  // The button is out of reach; the guard behind it answers anything that gets past it.
  expect(screen.getByRole('button', { name: 'Kaydet' })).toBeDisabled();
  expect(screen.getByRole('button', { name: 'İptal' })).toBeEnabled();
  const form = container.querySelector('form');
  if (form) fireEvent.submit(form);
  expect(
    await screen.findByText('Site listesi okunamadığı için kaydedilemedi. Önce listeyi yenile.'),
  ).toBeInTheDocument();
  expect(calls.some(([c]) => c === 'sites_update')).toBe(false);
});
