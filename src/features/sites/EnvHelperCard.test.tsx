import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { mockIPC } from '@tauri-apps/api/mocks';
import type { ComponentProps } from 'react';
import { MemoryRouter } from 'react-router';
import { ToastHost } from '../../components/Toast/ToastHost';
import { IpcError } from '../../lib/ipc';
import { useSitesStore } from '../../stores/sites';
import { useToasts } from '../../stores/toasts';
import { makeFinding, makeReport, makeSite, makeSitesView, makeSiteView } from '../../test/siteFixtures';
import type { DoctorReport, EnvChange, SitesView, SiteView } from '../../types';
import { EnvHelperCard } from './EnvHelperCard';
import { SitesPage } from './SitesPage';

const shop: SiteView = makeSiteView({
  site: makeSite({ aliases: [], forceHttps: false }),
  confPath: '/root/config/nginx/sites/20-shop.conf',
  customDir: '/root/config/nginx/sites/shop.custom',
});

const view: SitesView = makeSitesView({ sites: [shop], phpSeries: ['8.4'], wwwDir: '/root/www' });

/** A clean report: nothing here blocks the `.env` helper from being offered. */
const clean: DoctorReport = makeReport({
  findings: [makeFinding({ check: 'overall', severity: 'ok', title: 'Site hazır', detail: '' })],
});

const changes: EnvChange[] = [
  { key: 'APP_URL', from: 'http://localhost', to: 'https://shop.test' },
  { key: 'DB_PASSWORD', from: null, to: 'gizli-parola' },
];

function renderCard(rows: EnvChange[] | null, over: Partial<ComponentProps<typeof EnvHelperCard>> = {}) {
  const props = { onPreview: vi.fn(), onApply: vi.fn() };
  render(
    <>
      <EnvHelperCard siteId="shop" changes={rows} busy={false} {...props} {...over} />
      <ToastHost />
    </>,
  );
  return props;
}

type Handler = (args: unknown) => unknown;
function mock(handlers: Record<string, Handler> = {}) {
  const calls: Array<[string, unknown]> = [];
  mockIPC(
    (cmd, args) => {
      calls.push([cmd, args]);
      if (cmd === 'sites_list') return view;
      if (cmd === 'sites_doctor') return clean;
      if (cmd === 'sites_env_preview') return changes;
      return handlers[cmd]?.(args);
    },
    { shouldMockEvents: true },
  );
  return calls;
}

async function openDoctor() {
  render(
    <MemoryRouter initialEntries={['/sites']}>
      <SitesPage />
      <ToastHost />
    </MemoryRouter>,
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Doctor' }));
}

beforeEach(() => {
  useSitesStore.setState({ view: null, loading: false, saving: false, reports: {} });
  useToasts.setState({ toasts: [] });
});

test('an empty preview shows envNoChanges and no apply button', () => {
  renderCard([]);
  expect(screen.getByText('.env zaten StackPort ayarlarıyla uyumlu.')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Değişiklikleri uygula' })).not.toBeInTheDocument();
});

test('each change shows the key, the current value and the new one, with (yok) for a missing key', () => {
  renderCard([
    { key: 'APP_URL', from: 'http://localhost', to: 'https://shop.test' },
    { key: 'DB_DATABASE', from: null, to: 'shop' },
  ]);
  expect(screen.getByText('APP_URL')).toBeInTheDocument();
  expect(screen.getByText('http://localhost')).toBeInTheDocument();
  expect(screen.getByText('https://shop.test')).toBeInTheDocument();
  expect(screen.getByText('DB_DATABASE')).toBeInTheDocument();
  expect(screen.getByText('(yok)')).toBeInTheDocument();
  expect(screen.getByText('shop')).toBeInTheDocument();
  expect(screen.getAllByText('Şu an')).toHaveLength(2);
  expect(screen.getAllByText('Olacak')).toHaveLength(2);
  expect(screen.getByRole('button', { name: 'Değişiklikleri uygula' })).toBeEnabled();
});

test('the preview is asked for once when the card is opened', () => {
  const { onPreview } = renderCard(null);
  expect(onPreview).toHaveBeenCalledTimes(1);
  expect(screen.getByText('Yükleniyor…')).toBeInTheDocument();
});

test('a secret value is masked until its show toggle is pressed', async () => {
  renderCard([{ key: 'DB_PASSWORD', from: 'eski-parola', to: 'yeni-parola' }]);
  expect(screen.queryByText('yeni-parola')).not.toBeInTheDocument();
  expect(screen.queryByText('eski-parola')).not.toBeInTheDocument();
  expect(screen.getAllByText('••••••••')).toHaveLength(2);
  // A toggle button keeps one name and reports its state through `aria-pressed`.
  const show = screen.getByRole('button', { name: 'Göster: DB_PASSWORD' });
  expect(show).toHaveAttribute('aria-pressed', 'false');
  await userEvent.click(show);
  expect(screen.getByText('yeni-parola')).toBeInTheDocument();
  expect(screen.getByText('eski-parola')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Göster: DB_PASSWORD' })).toHaveAttribute('aria-pressed', 'true');
});

test('a non-secret key has no show toggle', () => {
  renderCard([{ key: 'APP_URL', from: null, to: 'https://shop.test' }]);
  expect(screen.queryByRole('button', { name: /Göster/ })).not.toBeInTheDocument();
});

test('an .env Laravel cannot load shows the message and hint in the card and offers no apply', () => {
  renderCard(null, {
    error: new IpcError({
      kind: 'configInvalid',
      message: '.env Laravel tarafından doğru okunamıyor',
      hint: 'Şu satırları düzelt: 4, 9',
    }),
  });
  expect(screen.getByText('.env Laravel tarafından doğru okunamıyor')).toBeInTheDocument();
  expect(screen.getByText('Şu satırları düzelt: 4, 9')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Değişiklikleri uygula' })).not.toBeInTheDocument();
});

test('apply invokes sites_env_apply with the exact rows and toasts envApplied', async () => {
  const calls = mock({ sites_env_apply: () => clean });
  await openDoctor();
  await userEvent.click(await screen.findByRole('button', { name: 'Değişiklikleri uygula' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'sites_env_apply')).toBe(true));
  // The masked row goes to the backend exactly as it came from the preview.
  expect(calls.find(([c]) => c === 'sites_env_apply')).toEqual(['sites_env_apply', { id: 'shop', changes }]);
  expect(
    await screen.findByText('.env güncellendi (yedek backups/env klasörüne alındı)'),
  ).toBeInTheDocument();
});

test('a conflict on apply is reported and the preview is run again', async () => {
  const calls = mock({
    sites_env_apply: () =>
      Promise.reject({
        kind: 'conflict',
        message: '.env bu arada değişti',
        hint: 'Önizlemeyi yenileyip yeniden dene',
      }),
  });
  await openDoctor();
  const apply = await screen.findByRole('button', { name: 'Değişiklikleri uygula' });
  const before = calls.filter(([c]) => c === 'sites_env_preview').length;
  await userEvent.click(apply);
  expect(await screen.findByText('.env bu arada değişti')).toBeInTheDocument();
  await waitFor(() =>
    expect(calls.filter(([c]) => c === 'sites_env_preview').length).toBeGreaterThan(before),
  );
});

test('an empty value says so instead of rendering a blank cell', () => {
  renderCard([{ key: 'DB_PASSWORD', from: 'eski', to: '' }]);
  // StackPort's own MySQL root password may be empty: "Olacak (boş)" has to be readable.
  expect(screen.getByText('(boş)')).toBeInTheDocument();
});
