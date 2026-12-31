import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { emit } from '@tauri-apps/api/event';
import { EVENTS } from '../../lib/events';
import { useJobsStore } from '../../stores/jobs';
import { useSettingsStore } from '../../stores/settings';
import { useToasts } from '../../stores/toasts';
import { endJob, mock, open, result, start } from './UninstallDialog.fixtures';

beforeEach(() => {
  useSettingsStore.setState({ saving: false, uninstallResults: [], uninstallRun: null });
  useJobsStore.setState({ jobs: {}, order: [] });
  useToasts.setState({ toasts: [] });
});

test('step results stream into the checklist and the final note offers to quit', async () => {
  const calls = mock({ settings_uninstall: () => 'job-1', app_quit: () => null });
  open();
  await start(calls);
  await emit(EVENTS.uninstallStep, result({ id: 'stopServices', message: '3 servis durduruldu' }));
  await emit(
    EVENTS.uninstallStep,
    result({ id: 'removeResolvers', status: 'skipped', message: 'Silinecek dosya yok' }),
  );
  expect(await screen.findByText('3 servis durduruldu')).toBeInTheDocument();
  expect(await screen.findByText('Silinecek dosya yok')).toBeInTheDocument();
  expect(screen.getByText('Atlandı')).toBeInTheDocument();
  // Nothing is over until the job says so, whatever the checklist already shows.
  expect(screen.queryByRole('button', { name: "StackPort'u kapat" })).not.toBeInTheDocument();
  await emit(EVENTS.uninstallStep, result({ id: 'removeRoot', message: 'Klasör silindi' }));
  expect(screen.queryByRole('button', { name: "StackPort'u kapat" })).not.toBeInTheDocument();
  endJob();
  expect(await screen.findByText('Kaldırma tamamlandı')).toBeInTheDocument();
  expect(screen.getByText("StackPort.app'i Çöp Kutusu'na taşıyarak kaldırmayı tamamla.")).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: "StackPort'u kapat" }));
  await waitFor(() => expect(calls.some(([cmd]) => cmd === 'app_quit')).toBe(true));
});

test('a failed step is shown as failed without stopping the list', async () => {
  const calls = mock({ settings_uninstall: () => 'job-1' });
  open();
  await start(calls);
  await emit(EVENTS.uninstallStep, result({ id: 'stopServices' }));
  await emit(
    EVENTS.uninstallStep,
    result({ id: 'removeResolvers', status: 'failed', message: 'Yönetici izni verilmedi' }),
  );
  await emit(EVENTS.uninstallStep, result({ id: 'removeRoot', message: 'Klasör silindi' }));
  endJob();
  expect(await screen.findByText('Yönetici izni verilmedi')).toBeInTheDocument();
  expect(screen.getByText('Başarısız')).toBeInTheDocument();
  expect(screen.getByText('Klasör silindi')).toBeInTheDocument();
  // A run with a failed step never reads as a finished one: no finished heading, no quit button.
  expect(await screen.findByText('Kaldırma tamamlanamadı, ayrıntılar İşler panelinde')).toBeInTheDocument();
  expect(screen.queryByText('Kaldırma tamamlandı')).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: "StackPort'u kapat" })).not.toBeInTheDocument();
  // The `.app` note is not a success signal — `uninstall::run::final_note` logs it after every
  // run — and this one did delete the root, so the folder half must stay away.
  expect(screen.getByText("StackPort.app'i Çöp Kutusu'na taşıyarak kaldırmayı tamamla.")).toBeInTheDocument();
});

test('a single failed result run is reported as failed', async () => {
  const calls = mock({ settings_uninstall: () => 'job-1' });
  open();
  await start(calls);
  // Ruling Q6: the root did not match what the dialog approved, so `run_all` reports once.
  await emit(
    EVENTS.uninstallStep,
    result({ id: 'removeRoot', status: 'failed', message: 'Kök klasör beklenenden farklı' }),
  );
  endJob();
  expect(await screen.findByText('Kaldırma tamamlanamadı, ayrıntılar İşler panelinde')).toBeInTheDocument();
  expect(screen.getByText('Kök klasör beklenenden farklı')).toBeInTheDocument();
  expect(screen.queryByText('Kaldırma tamamlandı')).not.toBeInTheDocument();
});

test('a failed run whose root survived names the folder', async () => {
  const calls = mock({ settings_uninstall: () => 'job-1' });
  useSettingsStore.setState({
    view: {
      ...(useSettingsStore.getState().view ?? ({} as never)),
      rootPath: '/Applications/StackPort',
    } as never,
  });
  open();
  await start(calls);
  await emit(
    EVENTS.uninstallStep,
    result({ id: 'removeRoot', status: 'failed', message: 'Bazı dosyalar silinemedi' }),
  );
  endJob();
  expect(await screen.findByText('Kaldırma tamamlanamadı, ayrıntılar İşler panelinde')).toBeInTheDocument();
  // The backend writes the same sentence into the job log; the dialog must say it where the user
  // looks — and, like `uninstall::run::final_note`, it keeps the `.app` half in both cases.
  expect(screen.getByText('Kalan klasörü elle sil: /Applications/StackPort')).toBeInTheDocument();
  expect(screen.getByText("StackPort.app'i Çöp Kutusu'na taşıyarak kaldırmayı tamamla.")).toBeInTheDocument();
});

// `run.failed` is the whole run's verdict — any failed step, or a job that did not end in
// `succeeded`. The folder is a different question, and only the `RemoveRoot` result answers it:
// a login item that would not go (the debug build) must not send the user hunting for a folder
// that is gone. `uninstall::run::final_note` branches the same way.
test('a failed run whose root was removed still says to trash the app', async () => {
  const calls = mock({ settings_uninstall: () => 'job-1' });
  useSettingsStore.setState({
    view: {
      ...(useSettingsStore.getState().view ?? ({} as never)),
      rootPath: '/Applications/StackPort',
    } as never,
  });
  open();
  await start(calls);
  await emit(EVENTS.uninstallStep, result({ id: 'removeRoot', status: 'done', message: 'Klasör silindi' }));
  await emit(
    EVENTS.uninstallStep,
    result({ id: 'removeResolvers', status: 'failed', message: 'Yönetici izni verilmedi' }),
  );
  endJob();
  expect(await screen.findByText('Kaldırma tamamlanamadı, ayrıntılar İşler panelinde')).toBeInTheDocument();
  expect(screen.getByText("StackPort.app'i Çöp Kutusu'na taşıyarak kaldırmayı tamamla.")).toBeInTheDocument();
  expect(screen.queryByText('Kalan klasörü elle sil: /Applications/StackPort')).not.toBeInTheDocument();
});

test('a run with no results is reported as failed', async () => {
  const calls = mock({ settings_uninstall: () => 'job-1' });
  open();
  await start(calls);
  endJob({ status: 'failed' });
  expect(await screen.findByText('Kaldırma tamamlanamadı, ayrıntılar İşler panelinde')).toBeInTheDocument();
  expect(screen.queryByText('Kaldırma tamamlandı')).not.toBeInTheDocument();
});
