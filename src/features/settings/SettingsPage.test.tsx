import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { emit } from '@tauri-apps/api/event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { EVENTS } from '../../lib/events';
import { useJobsStore } from '../../stores/jobs';
import { useServicesStore } from '../../stores/services';
import { useSettingsStore } from '../../stores/settings';
import { useToasts } from '../../stores/toasts';
import type { SettingsSaveResult } from '../../types';
import { config, mock, nginx, renderPage, view } from './SettingsPage.fixtures';

beforeEach(() => {
  useSettingsStore.setState({
    config: null,
    view: null,
    saving: false,
    pending: [],
    uninstallResults: [],
    uninstallRun: null,
  });
  useServicesStore.setState({ byId: {}, order: [], busy: {} });
  useJobsStore.setState({ jobs: {}, order: [] });
  useToasts.setState({ toasts: [] });
});

const saveResult = (over: Partial<SettingsSaveResult> = {}): SettingsSaveResult => ({
  view,
  consequences: [],
  applied: [],
  pending: [],
  ...over,
});

test('shows a loading state, then every section', async () => {
  mock();
  renderPage();
  expect(screen.getByText('Yükleniyor…')).toBeInTheDocument();
  expect(await screen.findByText('Genel')).toBeInTheDocument();
  for (const title of ['Açılış', 'Portlar', 'Terminal entegrasyonu', 'Klasör ve sürüm', 'Tehlikeli bölge'])
    expect(screen.getByText(title)).toBeInTheDocument();
  expect(screen.getByText('/Applications/StackPort')).toBeInTheDocument();
  expect(screen.getByText('0.1.0')).toBeInTheDocument();
});

test('the language field says which texts follow only at the next start', async () => {
  mock();
  renderPage();
  await screen.findByRole('combobox', { name: 'Dil' });
  expect(screen.getByText(/macOS'un kendi menüleri .* yeniden açılınca/)).toBeInTheDocument();
});

test('a failed settings_view shows the error state with a retry that calls the command again', async () => {
  let fail = true;
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'services_list') return [nginx];
    if (cmd === 'settings_view')
      return fail ? Promise.reject({ kind: 'internal', message: 'Ayarlar okunamadı' }) : view;
    return undefined;
  });
  renderPage();
  expect(await screen.findByText('Ayarlar okunamadı')).toBeInTheDocument();
  fail = false;
  await userEvent.click(screen.getByRole('button', { name: 'Tekrar dene' }));
  expect(await screen.findByText('Genel')).toBeInTheDocument();
  expect(calls.filter(([cmd]) => cmd === 'settings_view')).toHaveLength(2);
});

test('the login item toggle is disabled with its reason in a development build', async () => {
  mock(
    {},
    {
      ...view,
      loginItem: {
        supported: false,
        enabled: false,
        reason: 'Geliştirme sürümünde oturum açılışı ayarlanamaz',
      },
    },
  );
  renderPage();
  const toggle = await screen.findByLabelText('Bilgisayar açılışında başlat');
  expect(toggle).toBeDisabled();
  expect(screen.getByText('Geliştirme sürümünde oturum açılışı ayarlanamaz')).toBeInTheDocument();
});

test('toggling a service autostart sends services_set_autostart', async () => {
  const calls = mock({ services_set_autostart: () => ({ ...nginx, autostart: true }) });
  renderPage();
  await userEvent.click(await screen.findByLabelText('Nginx'));
  await waitFor(() => expect(calls.some(([cmd]) => cmd === 'services_set_autostart')).toBe(true));
  expect(calls.find(([cmd]) => cmd === 'services_set_autostart')).toEqual([
    'services_set_autostart',
    { id: 'nginx', enabled: true },
  ]);
});

test('pending consequences stay on the page after the save', async () => {
  const calls = mock({
    settings_update: () =>
      saveResult({
        consequences: [{ kind: 'resolverRewrite', detail: '/etc/resolver/test', needsAdmin: true }],
        pending: [{ kind: 'resolverRewrite', reason: 'Yönetici izni verilmedi', cancelled: true }],
      }),
  });
  renderPage();
  await screen.findByText('Genel');
  const form = screen.getByRole('form', { name: 'Genel' });
  await userEvent.selectOptions(within(form).getByLabelText('Tema'), 'dark');
  await userEvent.click(within(form).getByRole('button', { name: 'Kaydet' }));
  await waitFor(() => expect(calls.some(([cmd]) => cmd === 'settings_update')).toBe(true));
  expect(await screen.findByText('Tamamlanmayan adımlar')).toBeInTheDocument();
  expect(screen.getByText('Yönetici izni verilmedi')).toBeInTheDocument();
});

test('the PATH card shows one row per file with its state badge', async () => {
  mock();
  renderPage();
  expect(await screen.findByText('/Users/x/.zshrc')).toBeInTheDocument();
  expect(screen.getByText('/Users/x/.bash_profile')).toBeInTheDocument();
  expect(screen.getByText('Ekli')).toBeInTheDocument();
  expect(screen.getByText('Ekli değil')).toBeInTheDocument();
  expect(screen.getByText('Değişiklik yeni açılan terminallerde geçerli olur.')).toBeInTheDocument();
});

test('a load failure with a stale view shows the banner', async () => {
  // The settings store is app-wide: the view from an earlier visit survives a failed reload, and
  // silently rendering it would let the user edit settings that no longer exist.
  useSettingsStore.setState({ view, config });
  mockIPC((cmd) => {
    if (cmd === 'services_list') return [nginx];
    if (cmd === 'settings_view') return Promise.reject({ kind: 'io', message: 'Ayarlar okunamadı' });
    return undefined;
  });
  renderPage();
  expect(await screen.findByText('Ayarlar okunamadı')).toBeInTheDocument();
  expect(screen.getByText('Genel')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Tekrar dene' })).toBeInTheDocument();
});

test('a failed PATH write is reported as a PATH write', async () => {
  mock({
    settings_set_path_integration: () =>
      Promise.reject({ kind: 'io', message: '.zshrc yazılamadı', hint: 'Dosya izinlerini kontrol et' }),
  });
  renderPage();
  await userEvent.click(await screen.findByRole('button', { name: "PATH'ten çıkar" }));
  expect(await screen.findByText('PATH ayarı değiştirilemedi')).toBeInTheDocument();
  expect(screen.getAllByText('.zshrc yazılamadı').length).toBeGreaterThan(0);
  expect(screen.queryByText('Bilgiler yüklenemedi')).not.toBeInTheDocument();
});

test('an autostart checkbox is disabled while its own call is in flight', async () => {
  let answer: (status: unknown) => void = () => undefined;
  mockIPC((cmd) => {
    if (cmd === 'settings_view') return view;
    if (cmd === 'services_list') return [nginx];
    if (cmd === 'services_set_autostart')
      return new Promise((resolve) => {
        answer = resolve;
      });
    return undefined;
  });
  renderPage();
  const box = await screen.findByLabelText('Nginx');
  await userEvent.click(box);
  await waitFor(() => expect(box).toBeDisabled());
  answer({ ...nginx, autostart: true });
  await waitFor(() => expect(box).toBeEnabled());
});

// Spec §3.3: the TLD list is read-only here "ve DNS sayfasına bağlanır" — naming the DNS page in
// a sentence leaves the user to find it themselves.
test('the read-only TLD list links to the DNS page', async () => {
  mock();
  renderPage();
  expect(await screen.findByText('Alan adı uzantıları')).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'DNS sayfasını aç' })).toHaveAttribute('href', '/dns');
});

// `settings:changed` is emitted by surfaces that do not hand back a view (the tray, a boot pass).
// Without this the cards keep rendering — and the General card keeps *saving* — a stale config.
test('the page re-reads the view when settings change elsewhere', async () => {
  const calls = mock();
  renderPage();
  await screen.findByText('Genel');
  expect(calls.filter(([cmd]) => cmd === 'settings_view')).toHaveLength(1);
  await emit(EVENTS.settingsChanged, {});
  await waitFor(() => expect(calls.filter(([cmd]) => cmd === 'settings_view')).toHaveLength(2));
});

// `settings_update` emits `settings:changed` *before* it answers, so the reload it triggers can
// land after the save result did. Clearing `pending` on that reload would take the panel away
// while the user is still reading it.
test('a reload triggered by the save itself does not take the pending panel away', async () => {
  const calls = mock({
    settings_update: () =>
      saveResult({
        consequences: [{ kind: 'resolverRewrite', detail: '/etc/resolver/test', needsAdmin: true }],
        pending: [{ kind: 'resolverRewrite', reason: 'Yönetici izni verilmedi', cancelled: true }],
      }),
  });
  renderPage();
  await screen.findByText('Genel');
  const form = screen.getByRole('form', { name: 'Genel' });
  await userEvent.selectOptions(within(form).getByLabelText('Tema'), 'dark');
  await userEvent.click(within(form).getByRole('button', { name: 'Kaydet' }));
  expect(await screen.findByText('Tamamlanmayan adımlar')).toBeInTheDocument();
  await emit(EVENTS.settingsChanged, {});
  await waitFor(() => expect(calls.filter(([cmd]) => cmd === 'settings_view')).toHaveLength(2));
  expect(screen.getByText('Tamamlanmayan adımlar')).toBeInTheDocument();
});

// The other half of that rule: the panel belongs to one save, and the "Uygulanan adımlar" card it
// goes with is local state that dies with the mount.
test('a pending panel from an earlier visit does not come back on the next mount', async () => {
  mock();
  useSettingsStore.setState({
    pending: [{ kind: 'resolverRewrite', reason: 'Yönetici izni verilmedi', cancelled: true }],
  });
  renderPage();
  await screen.findByText('Genel');
  expect(screen.queryByText('Tamamlanmayan adımlar')).not.toBeInTheDocument();
});

/**
 * Item 21: the run banner and `dismissUninstallRun` were wired correctly by inspection, which is
 * exactly the kind of correctness that rots. A finished run leaves a banner on the Settings page
 * — the only way back to the dialog once it has been hidden — and closing that dialog is what
 * forgets the run, so the next open starts from a fresh plan.
 */
test('closing the dialog reached from the finished-run banner clears the banner', async () => {
  mock();
  useSettingsStore.setState({ uninstallRun: { jobId: 'job-1', finished: true, failed: false } });
  renderPage();

  const banner = await screen.findByText('Kaldırma tamamlandı');
  expect(banner).toBeInTheDocument();

  await userEvent.click(screen.getByRole('button', { name: 'Göster' }));
  const dialog = await screen.findByRole('dialog');
  await userEvent.click(within(dialog).getByRole('button', { name: 'Kapat' }));

  expect(useSettingsStore.getState().uninstallRun).toBeNull();
  await waitFor(() => expect(screen.queryByText('Kaldırma tamamlandı')).not.toBeInTheDocument());
});
