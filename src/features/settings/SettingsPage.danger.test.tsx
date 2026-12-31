import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { emit } from '@tauri-apps/api/event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { EVENTS } from '../../lib/events';
import { useJobsStore } from '../../stores/jobs';
import { useServicesStore } from '../../stores/services';
import { useSettingsStore } from '../../stores/settings';
import { useToasts } from '../../stores/toasts';
import type { JobUpdate, UninstallStep } from '../../types';
import { config, mock, nginx, renderPage } from './SettingsPage.fixtures';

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

const uninstallPlan: UninstallStep[] = [
  {
    id: 'stopServices',
    title: 'Servisleri durdur',
    detail: 'nginx, php-fpm',
    needsAdmin: false,
    optional: false,
  },
];

const jobUpdate = (over: Partial<JobUpdate> = {}): JobUpdate => ({
  id: 'job-1',
  kind: 'uninstall',
  title: 'StackPort kaldırılıyor',
  status: 'succeeded',
  progress: null,
  message: null,
  error: null,
  line: null,
  ...over,
});

/** Opens the uninstall dialog and starts the run the page's banner is about. */
async function startUninstall(calls: Array<[string, unknown]>) {
  await userEvent.click(await screen.findByRole('button', { name: "StackPort'u kaldır" }));
  await screen.findByText('Servisleri durdur');
  await userEvent.click(screen.getByRole('button', { name: 'Kaldırmayı başlat' }));
  await waitFor(() => expect(calls.some(([cmd]) => cmd === 'settings_uninstall')).toBe(true));
  await emit(EVENTS.uninstallStep, {
    id: 'stopServices',
    title: 'Servisleri durdur',
    status: 'done',
    message: '3 servis durduruldu',
  });
  expect(await screen.findByText('3 servis durduruldu')).toBeInTheDocument();
}

test('the danger zone confirms before re-running the setup', async () => {
  const calls = mock({
    settings_rerun_setup: () => ({
      configured: true,
      rootPath: '/Applications/StackPort',
      defaultRoot: '/Applications/StackPort',
      setup: { ...config.setup, completed: false, dns: 'pending' },
    }),
  });
  renderPage();
  await userEvent.click(await screen.findByRole('button', { name: 'Sistem kurulumunu yeniden çalıştır' }));
  const dialog = await screen.findByRole('dialog');
  expect(calls.some(([cmd]) => cmd === 'settings_rerun_setup')).toBe(false);
  await userEvent.click(within(dialog).getByRole('button', { name: 'Onayla' }));
  await waitFor(() => expect(calls.some(([cmd]) => cmd === 'settings_rerun_setup')).toBe(true));
});

test('hide keeps the run and show reopens it', async () => {
  const calls = mock({
    settings_uninstall_plan: () => uninstallPlan,
    settings_uninstall: () => 'job-1',
  });
  renderPage();
  await startUninstall(calls);
  // "Gizle" is the one way out of a run that hangs: the dialog goes, the run stays.
  await userEvent.click(screen.getByRole('button', { name: 'Gizle' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  expect(useSettingsStore.getState().uninstallRun).not.toBeNull();
  expect(screen.getByText('Kaldırma çalışıyor…')).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Göster' }));
  expect(await screen.findByRole('dialog')).toBeInTheDocument();
  expect(screen.getByText('3 servis durduruldu')).toBeInTheDocument();
  expect(calls.filter(([cmd]) => cmd === 'settings_uninstall')).toHaveLength(1);
});

test('a run finishing while hidden is reported by the banner', async () => {
  const calls = mock({
    settings_uninstall_plan: () => uninstallPlan,
    settings_uninstall: () => 'job-1',
  });
  renderPage();
  await startUninstall(calls);
  await userEvent.click(screen.getByRole('button', { name: 'Gizle' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  useJobsStore.getState().applyUpdate(jobUpdate());
  expect(await screen.findByText('Kaldırma tamamlandı')).toBeInTheDocument();
  expect(screen.queryByText('Kaldırma çalışıyor…')).not.toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Göster' })).toBeInTheDocument();
});

// Two dangerous flows must not be startable on top of each other. Re-running the setup swaps the
// whole window for the wizard, and the banner and the dialog are the only two surfaces a running
// uninstall has — both live inside the router, so they would go with it while the run carried on
// deleting the root behind a wizard that is being deleted under it.
test('the danger zone is locked while an uninstall runs', async () => {
  const calls = mock({
    settings_uninstall_plan: () => uninstallPlan,
    settings_uninstall: () => 'job-1',
  });
  renderPage();
  await startUninstall(calls);
  await userEvent.click(screen.getByRole('button', { name: 'Gizle' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  expect(screen.getByRole('button', { name: 'Sistem kurulumunu yeniden çalıştır' })).toBeDisabled();
  expect(screen.getByRole('button', { name: "StackPort'u kaldır" })).toBeDisabled();
  expect(screen.getByText('Kaldırma çalışırken kullanılamaz')).toBeInTheDocument();
  expect(calls.some(([cmd]) => cmd === 'settings_rerun_setup')).toBe(false);
});

// The uninstall raises the store's `saving` for the whole run. Handing that to the cards as
// `loading` would put a spinner on three buttons and claim three saves are in flight.
test('an uninstall disables the other save buttons instead of spinning them', async () => {
  const calls = mock({
    settings_uninstall_plan: () => uninstallPlan,
    settings_uninstall: () => 'job-1',
  });
  renderPage();
  await screen.findByText('Genel');
  const general = screen.getByRole('form', { name: 'Genel' });
  await userEvent.selectOptions(within(general).getByLabelText('Tema'), 'dark');
  await startUninstall(calls);
  await userEvent.click(screen.getByRole('button', { name: 'Gizle' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  for (const form of ['Genel', 'Portlar']) {
    const save = within(screen.getByRole('form', { name: form })).getByRole('button', { name: 'Kaydet' });
    expect(save).toBeDisabled();
    expect(save).not.toHaveAttribute('aria-busy');
  }
  const path = screen.getByRole('button', { name: "PATH'ten çıkar" });
  expect(path).toBeDisabled();
  expect(path).not.toHaveAttribute('aria-busy');
});

// The banner renders outside the `view` guard; the dialog it reopens has to do the same, or
// "Göster" is a button that does nothing on the one page state where the run is all there is.
test('a hidden run can be reopened even when the settings view could not be loaded', async () => {
  mockIPC((cmd) => {
    if (cmd === 'services_list') return [nginx];
    if (cmd === 'settings_view') return Promise.reject({ kind: 'io', message: 'Ayarlar okunamadı' });
    return undefined;
  });
  useSettingsStore.setState({ uninstallRun: { jobId: 'job-1', finished: false, failed: false } });
  renderPage();
  await userEvent.click(await screen.findByRole('button', { name: 'Göster' }));
  expect(await screen.findByRole('dialog')).toBeInTheDocument();
  expect(screen.getByText('Kaldırılıyor…')).toBeInTheDocument();
});
