import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useDoctorStore } from '../../stores/doctor';
import { usePackagesStore } from '../../stores/packages';
import { useServicesStore } from '../../stores/services';
import { useSettingsStore } from '../../stores/settings';
import { useSitesStore } from '../../stores/sites';
import { useToasts } from '../../stores/toasts';
import { mock, renderPage, sitesView } from './DashboardPage.fixtures';

beforeEach(() => {
  usePackagesStore.setState({ catalog: [], loading: false });
  useServicesStore.setState({ byId: {}, order: [], busy: {} });
  useSettingsStore.setState({ config: null });
  useSitesStore.setState({ view: null, loading: false, saving: false, reports: {} });
  useDoctorStore.setState({ report: null, loading: false, fixing: null });
  useToasts.setState({ toasts: [] });
});

test('the sites card lists each site with a clickable URL', async () => {
  mock({ sites_list: () => sitesView });
  renderPage();
  expect(await screen.findByText('Shop')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'https://shop.test' })).toBeInTheDocument();
  expect(screen.getByText('Gone')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'https://gone.test' })).toBeInTheDocument();
});

test('dashboard navigation actions are direct links without nested buttons', async () => {
  mock({ sites_list: () => sitesView });
  renderPage();
  const sitesLink = await screen.findByRole('link', { name: "Siteler'e git" });
  expect(sitesLink).toHaveAttribute('href', '/sites');
  expect(sitesLink.querySelector('button')).toBeNull();
});

test('the URL button invokes system_open_url with the site url', async () => {
  const calls = mock({ sites_list: () => sitesView, system_open_url: () => undefined });
  renderPage();
  const button = await screen.findByRole('button', { name: 'https://shop.test' });
  await userEvent.click(button);
  await waitFor(() =>
    expect(
      calls.some(([c, a]) => c === 'system_open_url' && (a as { url: string }).url === 'https://shop.test'),
    ).toBe(true),
  );
});

// M2: the URL button follows the same rule as the Sites page's own card — nginx running is what
// decides whether anything answers. A missing project folder is shown as a badge, not a disabled
// button, exactly like SiteCard.tsx does.
test('a site whose folder is missing keeps a usable URL button and wears the folder-missing badge', async () => {
  mock({ sites_list: () => sitesView });
  renderPage();
  expect(await screen.findByRole('button', { name: 'https://gone.test' })).toBeEnabled();
  expect(screen.getByRole('button', { name: 'https://shop.test' })).toBeEnabled();
  expect(screen.getByText('Klasör bulunamadı')).toBeInTheDocument();
});

test('every URL button goes inert together while nginx is not running', async () => {
  mock({ sites_list: () => ({ ...sitesView, nginxRunning: false }) });
  renderPage();
  expect(await screen.findByRole('button', { name: 'https://shop.test' })).toBeDisabled();
  expect(screen.getByRole('button', { name: 'https://gone.test' })).toBeDisabled();
});

test('with no sites the card shows dashboard.noSitesYet', async () => {
  mock({ sites_list: () => ({ ...sitesView, sites: [] }) });
  renderPage();
  expect(await screen.findByText('Henüz site eklemedin.')).toBeInTheDocument();
});

// Not one of the brief's four named tests, but required by the dispatch note on
// `useSitesStore.load()`: an unparseable sites.json rejects the promise, and the card has to
// show that failure inline without ever throwing out of render or claiming "no sites yet".
test('a failed sites load shows the backend message without breaking the rest of the dashboard', async () => {
  mock({
    sites_list: () => Promise.reject({ kind: 'configInvalid', message: 'sites.json okunamadı' }),
  });
  renderPage();
  expect(await screen.findByText('sites.json okunamadı')).toBeInTheDocument();
  expect(screen.queryByText('Henüz site eklemedin.')).not.toBeInTheDocument();
  expect(await screen.findByText('27.3.1')).toBeInTheDocument();
  expect(screen.getByRole('link', { name: "Siteler'e git" })).toBeInTheDocument();
});

// M1: `useSitesStore.load()` only assigns `view` on success, so a session that already has a good
// list from an earlier visit (the Sites page, or an earlier mount of this same card) keeps `view`
// populated even when this mount's own reload rejects. The stale rows must not hide that failure.
test('a list carried over from an earlier successful load still shows a later load failure', async () => {
  useSitesStore.setState({ view: sitesView });
  mock({
    sites_list: () => Promise.reject({ kind: 'configInvalid', message: 'sites.json okunamadı' }),
  });
  renderPage();
  expect(await screen.findByText('sites.json okunamadı')).toBeInTheDocument();
  expect(screen.getByText('Shop')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'https://shop.test' })).toBeInTheDocument();
  expect(screen.queryByText('Henüz site eklemedin.')).not.toBeInTheDocument();
});

// M6: every IPC rejection in this file goes through `reportError`, so a cancelled dialog answers
// with a warn toast instead of `notifyError`'s red one. `system_reveal` (the "Finder'da göster"
// button) is one of the call sites that changed.
test('a cancelled Finder reveal reports as a warn toast, not a red one', async () => {
  mock({
    sites_list: () => sitesView,
    system_reveal: () => Promise.reject({ kind: 'cancelled', message: 'İptal edildi' }),
  });
  renderPage();
  await userEvent.click(await screen.findByRole('button', { name: "Finder'da göster" }));
  await waitFor(() => expect(useToasts.getState().toasts).toHaveLength(1));
  expect(useToasts.getState().toasts[0]).toMatchObject({ tone: 'warn', title: 'İptal edildi' });
});

// The page used to build `http://phpmyadmin.localhost:<http port>/` itself, next to the Rust
// `services::phpmyadmin::site_url` that decides the real address. One of the two would drift;
// the backend's answer is now the only one.
test('the phpMyAdmin button opens the URL the backend view carries', async () => {
  const calls = mock({
    sites_list: () => sitesView,
    packages_catalog: () => [
      {
        id: 'phpmyadmin',
        name: 'phpMyAdmin',
        kind: 'webApp',
        updates: [], newSeries: [],
        versions: [
          { version: '5.2.3', series: null, isDefault: true, lts: false, installed: true, path: '/p' },
        ],
      },
    ],
    services_list: () => [
      {
        id: 'nginx',
        name: 'Nginx',
        kind: 'nginx',
        version: '1.29.3',
        state: 'running',
        pid: 12,
        startedAt: null,
        message: null,
        error: null,
        autostart: true,
        endpoint: '0.0.0.0:8080',
        restarts: 0,
        supportsReload: true,
      },
    ],
    mysql_get_view: () => ({ phpmyadminUrl: 'http://phpmyadmin.localhost:8080' }),
    system_open_url: () => undefined,
  });
  renderPage();
  const button = await screen.findByRole('button', { name: "phpMyAdmin'i aç" });
  await waitFor(() => expect(button).toBeEnabled());
  await userEvent.click(button);
  await waitFor(() =>
    expect(
      calls.some(
        ([c, a]) =>
          c === 'system_open_url' && (a as { url: string }).url === 'http://phpmyadmin.localhost:8080',
      ),
    ).toBe(true),
  );
});

const stoppedNginx = {
  id: 'nginx',
  name: 'Nginx 1.30.5',
  kind: 'nginx',
  version: '1.30.5',
  state: 'stopped' as const,
  pid: null,
  startedAt: null,
  message: null,
  error: null,
  autostart: true,
  endpoint: 'http://localhost',
  restarts: 0,
  supportsReload: true,
};

// The dashboard carries one quick start/stop toggle per row so the most common action does not
// need a page change. The full control surface stays on the Services page.
test('the row toggle starts a stopped service and confirms with a toast', async () => {
  mock({
    services_list: () => [stoppedNginx],
    services_start: () => ({ ...stoppedNginx, state: 'running', pid: 4242 }),
  });
  renderPage();
  const button = await screen.findByRole('button', { name: 'Başlat' });
  await userEvent.click(button);
  await waitFor(() => expect(useToasts.getState().toasts).toHaveLength(1));
  expect(useToasts.getState().toasts[0]).toMatchObject({ tone: 'ok', title: 'Nginx 1.30.5 başlatıldı' });
});

test('a running row offers the stop side and hides the version already in the name', async () => {
  mock({
    services_list: () => [{ ...stoppedNginx, state: 'running', pid: 4242 }],
    services_stop: () => ({ ...stoppedNginx, state: 'stopped', pid: null }),
  });
  renderPage();
  const button = await screen.findByRole('button', { name: 'Durdur' });
  expect(screen.queryByText('1.30.5')).not.toBeInTheDocument();
  await userEvent.click(button);
  await waitFor(() => expect(useToasts.getState().toasts).toHaveLength(1));
  expect(useToasts.getState().toasts[0]).toMatchObject({ tone: 'ok', title: 'Nginx 1.30.5 durduruldu' });
});
