import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { emit } from '@tauri-apps/api/event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { useState } from 'react';
import { EVENTS } from '../../lib/events';
import { useJobsStore } from '../../stores/jobs';
import { useSettingsStore } from '../../stores/settings';
import { useToasts } from '../../stores/toasts';
import { UninstallDialog } from './UninstallDialog';
import { endJob, mock, open, result, start, steps } from './UninstallDialog.fixtures';

beforeEach(() => {
  useSettingsStore.setState({ saving: false, uninstallResults: [], uninstallRun: null });
  useJobsStore.setState({ jobs: {}, order: [] });
  useToasts.setState({ toasts: [] });
});

test('the plan is shown before anything happens', async () => {
  const calls = mock();
  open();
  for (const step of steps) {
    expect(await screen.findByText(step.title)).toBeInTheDocument();
    expect(screen.getByText(step.detail)).toBeInTheDocument();
  }
  expect(screen.getAllByText('Şifre sorulacak')).toHaveLength(1);
  expect(calls.some(([cmd]) => cmd === 'settings_uninstall')).toBe(false);
  expect(calls[0]).toEqual(['settings_uninstall_plan', { options: { keepWww: true, confirmation: '' } }]);
});

test('keeping www is the default and deleting it needs the typed phrase', async () => {
  const calls = mock();
  open();
  const keep = await screen.findByLabelText('www klasörünü koru (önerilen)');
  expect(keep).toBeChecked();
  expect(screen.getByRole('button', { name: 'Kaldırmayı başlat' })).toBeEnabled();
  await userEvent.click(keep);
  const confirmation = await screen.findByLabelText('Onaylamak için StackPort yaz');
  expect(screen.getByRole('button', { name: 'Kaldırmayı başlat' })).toBeDisabled();
  await userEvent.type(confirmation, 'stackport');
  expect(screen.getByRole('button', { name: 'Kaldırmayı başlat' })).toBeDisabled();
  await userEvent.clear(confirmation);
  await userEvent.type(confirmation, 'StackPort');
  expect(screen.getByRole('button', { name: 'Kaldırmayı başlat' })).toBeEnabled();
  // The root step's text depends on keepWww, so the plan is asked again when it flips.
  await waitFor(() => expect(calls.filter(([cmd]) => cmd === 'settings_uninstall_plan')).toHaveLength(2));
  expect(calls.filter(([cmd]) => cmd === 'settings_uninstall_plan')[1]).toEqual([
    'settings_uninstall_plan',
    { options: { keepWww: false, confirmation: '' } },
  ]);
});

test('closing is impossible while the run is in flight', async () => {
  const onClose = vi.fn();
  const calls = mock({ settings_uninstall: () => 'job-1' });
  open(onClose);
  await start(calls);
  expect(screen.queryByRole('button', { name: 'Kapat' })).not.toBeInTheDocument();
  await userEvent.keyboard('{Escape}');
  await userEvent.click(screen.getByTestId('modal-backdrop'));
  expect(onClose).not.toHaveBeenCalled();
  expect(screen.getByRole('dialog')).toBeInTheDocument();
  // Once the job ends the way out is back.
  endJob();
  expect(await screen.findByRole('button', { name: 'Kapat' })).toBeInTheDocument();
});

test('a second start is refused while a run is in flight', async () => {
  const calls = mock({ settings_uninstall: () => 'job-1' });
  const { rerender } = render(<UninstallDialog open onClose={() => undefined} />);
  await start(calls);
  await emit(EVENTS.uninstallStep, result({ id: 'stopServices', message: '3 servis durduruldu' }));
  expect(await screen.findByText('3 servis durduruldu')).toBeInTheDocument();
  // Navigating away and back must show the live run, not a fresh plan with a live start button.
  rerender(<UninstallDialog open={false} onClose={() => undefined} />);
  rerender(<UninstallDialog open onClose={() => undefined} />);
  expect(await screen.findByText('3 servis durduruldu')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Kaldırmayı başlat' })).not.toBeInTheDocument();
  expect(calls.filter(([cmd]) => cmd === 'settings_uninstall')).toHaveLength(1);
  expect(calls.filter(([cmd]) => cmd === 'settings_uninstall_plan')).toHaveLength(1);
});

test('a dismissed run is forgotten and the next open starts from the plan', async () => {
  const calls = mock({ settings_uninstall: () => 'job-1' });
  // The real page owns `open`, and closing a finished run dismisses it in the same batch.
  function Harness() {
    const [open, setOpen] = useState(true);
    return (
      <>
        <UninstallDialog open={open} onClose={() => setOpen(false)} />
        <button type="button" onClick={() => setOpen(true)}>
          Yeniden aç
        </button>
      </>
    );
  }
  render(<Harness />);
  await start(calls);
  await emit(EVENTS.uninstallStep, result({ id: 'stopServices', message: '3 servis durduruldu' }));
  endJob();
  await screen.findByText('Kaldırma tamamlandı');
  await userEvent.click(screen.getByRole('button', { name: 'Kapat' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  await userEvent.click(screen.getByRole('button', { name: 'Yeniden aç' }));
  expect(await screen.findByRole('button', { name: 'Kaldırmayı başlat' })).toBeEnabled();
  expect(screen.queryByText('3 servis durduruldu')).not.toBeInTheDocument();
  expect(calls.filter(([cmd]) => cmd === 'settings_uninstall_plan')).toHaveLength(2);
});

test('a conflict from the plan call is a toast, not a run', async () => {
  // The backend refuses to plan while any job is unfinished: it is an ordinary error, not the
  // start of anything — no checklist, no run in the store, and no way to press start.
  const calls: Array<[string, unknown]> = [];
  mockIPC(
    (cmd, args) => {
      calls.push([cmd, args]);
      if (cmd === 'settings_uninstall_plan')
        return Promise.reject({
          kind: 'conflict',
          message: 'Bir iş çalışırken kaldırma başlatılamaz',
          hint: 'İşler panelinden bekleyen işi izle',
        });
      return undefined;
    },
    { shouldMockEvents: true },
  );
  open();
  expect(await screen.findAllByText('Bir iş çalışırken kaldırma başlatılamaz')).not.toHaveLength(0);
  expect(screen.getByRole('button', { name: 'Kaldırmayı başlat' })).toBeDisabled();
  expect(screen.queryByText('Servisleri durdur')).not.toBeInTheDocument();
  expect(calls.some(([cmd]) => cmd === 'settings_uninstall')).toBe(false);
  expect(useSettingsStore.getState().uninstallRun).toBeNull();
});
