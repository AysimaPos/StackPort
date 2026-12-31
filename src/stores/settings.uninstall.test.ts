import { emit } from '@tauri-apps/api/event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { EVENTS } from '../lib/events';
import { useJobsStore } from './jobs';
import { useSettingsStore } from './settings';
import type { JobUpdate, StepResult } from '../types';

beforeEach(() => {
  useSettingsStore.setState({
    config: null,
    view: null,
    saving: false,
    pending: [],
    uninstallResults: [],
    uninstallRun: null,
  });
  useJobsStore.setState({ jobs: {}, order: [] });
});

const stopResult: StepResult = {
  id: 'stopServices',
  title: 'Servisleri durdur',
  status: 'done',
  message: 'Durduruldu',
};

const jobUpdate = (over: Partial<JobUpdate> = {}): JobUpdate => ({
  id: 'job-7',
  kind: 'uninstall',
  title: 'StackPort kaldırılıyor',
  status: 'succeeded',
  progress: null,
  message: null,
  error: null,
  line: null,
  ...over,
});

/** The job ticker is app-wide (`App.tsx`); a store test feeds it by hand. */
const endJob = (over: Partial<JobUpdate> = {}) => useJobsStore.getState().applyUpdate(jobUpdate(over));

test('uninstall starts a run that outlives the dialog and ends only when the job does', async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC(
    (cmd, args) => {
      calls.push([cmd, args]);
      if (cmd === 'settings_uninstall_plan')
        return [
          {
            id: 'stopServices',
            title: 'Servisleri durdur',
            detail: 'nginx, mysql',
            needsAdmin: false,
            optional: false,
          },
        ];
      if (cmd === 'settings_uninstall') return 'job-7';
      return undefined;
    },
    { shouldMockEvents: true },
  );
  const options = { keepWww: true, confirmation: '' };
  // A previous run's answers are gone the moment a new one starts.
  useSettingsStore.setState({ uninstallResults: [stopResult] });
  const plan = await useSettingsStore.getState().uninstallPlan(options);
  expect(calls[0]).toEqual(['settings_uninstall_plan', { options }]);
  expect(plan).toHaveLength(1);
  const jobId = await useSettingsStore.getState().uninstall(options);
  expect(calls[1]).toEqual(['settings_uninstall', { options }]);
  expect(jobId).toBe('job-7');
  expect(useSettingsStore.getState().uninstallResults).toEqual([]);
  expect(useSettingsStore.getState().uninstallRun).toEqual({
    jobId: 'job-7',
    finished: false,
    failed: false,
  });
  // `saving` covers the whole run, not just the call that hands back the id.
  expect(useSettingsStore.getState().saving).toBe(true);
  endJob();
  await vi.waitFor(() => expect(useSettingsStore.getState().uninstallRun?.finished).toBe(true));
  expect(useSettingsStore.getState().saving).toBe(false);
});

test('steps that arrive while the dialog is closed are not lost', async () => {
  mockIPC((cmd) => (cmd === 'settings_uninstall' ? 'job-7' : undefined), { shouldMockEvents: true });
  // No component is mounted at all: the subscription belongs to the run, not to a dialog.
  await useSettingsStore.getState().uninstall({ keepWww: true, confirmation: '' });
  await emit(EVENTS.uninstallStep, stopResult);
  await vi.waitFor(() => expect(useSettingsStore.getState().uninstallResults).toEqual([stopResult]));
  endJob();
  await vi.waitFor(() => expect(useSettingsStore.getState().uninstallRun?.finished).toBe(true));
  // The listener goes with the run: a stray event afterwards records nothing.
  await emit(EVENTS.uninstallStep, { ...stopResult, id: 'removeRoot', message: 'Sonradan geldi' });
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(useSettingsStore.getState().uninstallResults).toEqual([stopResult]);
});

test('a second uninstall while one is in flight is refused', async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC(
    (cmd, args) => {
      calls.push([cmd, args]);
      return cmd === 'settings_uninstall' ? 'job-7' : undefined;
    },
    { shouldMockEvents: true },
  );
  const options = { keepWww: true, confirmation: '' };
  await useSettingsStore.getState().uninstall(options);
  await expect(useSettingsStore.getState().uninstall(options)).rejects.toMatchObject({
    kind: 'conflict',
  });
  expect(calls.filter(([cmd]) => cmd === 'settings_uninstall')).toHaveLength(1);
  // Once it has ended, the run has to be dismissed before another one can start.
  endJob();
  await vi.waitFor(() => expect(useSettingsStore.getState().uninstallRun?.finished).toBe(true));
  useSettingsStore.getState().dismissUninstallRun();
  expect(useSettingsStore.getState().uninstallRun).toBeNull();
  expect(useSettingsStore.getState().uninstallResults).toEqual([]);
  await useSettingsStore.getState().uninstall(options);
  expect(calls.filter(([cmd]) => cmd === 'settings_uninstall')).toHaveLength(2);
});

test('a run is failed when a step failed, and when it reported nothing at all', async () => {
  mockIPC((cmd) => (cmd === 'settings_uninstall' ? 'job-7' : undefined), { shouldMockEvents: true });
  await useSettingsStore.getState().uninstall({ keepWww: true, confirmation: '' });
  await emit(EVENTS.uninstallStep, { ...stopResult, status: 'skipped', message: 'Zaten duruyordu' });
  await emit(EVENTS.uninstallStep, {
    id: 'removeRoot',
    title: 'Kök klasörü sil',
    status: 'failed',
    message: 'Kök klasör beklenenden farklı',
  });
  endJob();
  await vi.waitFor(() => expect(useSettingsStore.getState().uninstallRun?.finished).toBe(true));
  // `skipped` is a success; one `failed` is enough to make the run one.
  expect(useSettingsStore.getState().uninstallRun?.failed).toBe(true);

  useSettingsStore.getState().dismissUninstallRun();
  useSettingsStore.setState({ uninstallRun: null });
  useJobsStore.setState({ jobs: {}, order: [] });
  await useSettingsStore.getState().uninstall({ keepWww: true, confirmation: '' });
  endJob({ status: 'failed' });
  await vi.waitFor(() => expect(useSettingsStore.getState().uninstallRun?.finished).toBe(true));
  // A job that ends without a single result removed nothing — never a success.
  expect(useSettingsStore.getState().uninstallRun?.failed).toBe(true);
});

test('applyUninstallStep appends and then replaces the entry with the same id', () => {
  const stop: StepResult = {
    id: 'stopServices',
    title: 'Servisleri durdur',
    status: 'done',
    message: 'Durduruldu',
  };
  // Ruling Q6: a run may end with a single `Failed` result instead of one per step, and a
  // `Skipped` step is a success — the list carries whatever arrives, keyed by id.
  const root: StepResult = {
    id: 'removeRoot',
    title: 'Kök klasörü sil',
    status: 'failed',
    message: 'Kök klasör beklenenden farklı',
  };
  const { applyUninstallStep } = useSettingsStore.getState();
  // A step with no run behind it is a late event from a run that was already dismissed.
  applyUninstallStep(stop);
  expect(useSettingsStore.getState().uninstallResults).toEqual([]);
  useSettingsStore.setState({ uninstallRun: { jobId: 'job-7', finished: false, failed: false } });
  applyUninstallStep(stop);
  applyUninstallStep(root);
  expect(useSettingsStore.getState().uninstallResults).toEqual([stop, root]);
  applyUninstallStep({ ...stop, status: 'skipped', message: 'Zaten duruyordu' });
  expect(useSettingsStore.getState().uninstallResults).toEqual([
    { ...stop, status: 'skipped', message: 'Zaten duruyordu' },
    root,
  ]);
});

test('a timed out run is reported as failed', async () => {
  vi.useFakeTimers();
  try {
    mockIPC((cmd) => (cmd === 'settings_uninstall' ? 'job-7' : undefined), { shouldMockEvents: true });
    await useSettingsStore.getState().uninstall({ keepWww: true, confirmation: '' });
    await emit(EVENTS.uninstallStep, stopResult);
    // The job never ends: `waitForJob` gives up after its own timeout and rejects.
    await vi.advanceTimersByTimeAsync(30 * 60_000 + 1);
    expect(useSettingsStore.getState().uninstallRun?.finished).toBe(true);
    // Three steps done and a fourth that hung is not a finished uninstall.
    expect(useSettingsStore.getState().uninstallRun?.failed).toBe(true);
    expect(useSettingsStore.getState().saving).toBe(false);
  } finally {
    vi.useRealTimers();
  }
});

test('a cancelled job is reported as failed', async () => {
  mockIPC((cmd) => (cmd === 'settings_uninstall' ? 'job-7' : undefined), { shouldMockEvents: true });
  await useSettingsStore.getState().uninstall({ keepWww: true, confirmation: '' });
  await emit(EVENTS.uninstallStep, stopResult);
  endJob({ status: 'cancelled' });
  await vi.waitFor(() => expect(useSettingsStore.getState().uninstallRun?.finished).toBe(true));
  // Every step that reported was a success; the job itself was not.
  expect(useSettingsStore.getState().uninstallRun?.failed).toBe(true);
});

test('dismissUninstallRun refuses while the run is in flight', async () => {
  mockIPC((cmd) => (cmd === 'settings_uninstall' ? 'job-7' : undefined), { shouldMockEvents: true });
  await useSettingsStore.getState().uninstall({ keepWww: true, confirmation: '' });
  await emit(EVENTS.uninstallStep, stopResult);
  await vi.waitFor(() => expect(useSettingsStore.getState().uninstallResults).toEqual([stopResult]));
  useSettingsStore.getState().dismissUninstallRun();
  // Nulling the run mid-flight would silently drop every step still to come.
  expect(useSettingsStore.getState().uninstallRun).not.toBeNull();
  expect(useSettingsStore.getState().uninstallResults).toEqual([stopResult]);
  endJob();
  await vi.waitFor(() => expect(useSettingsStore.getState().uninstallRun?.finished).toBe(true));
  useSettingsStore.getState().dismissUninstallRun();
  expect(useSettingsStore.getState().uninstallRun).toBeNull();
});
