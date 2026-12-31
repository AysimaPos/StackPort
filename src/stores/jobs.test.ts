import { setLanguage } from '../i18n';
import { cancelJobWaits, useJobsStore, waitForJob } from './jobs';

const base = { id: 'j1', kind: 'install', title: 'PHP', progress: 0, message: null, error: null } as const;

beforeEach(() => useJobsStore.setState({ jobs: {}, order: [] }));

test('accumulates log lines and keeps order', () => {
  const { applyUpdate } = useJobsStore.getState();
  applyUpdate({ ...base, status: 'running', line: 'a' });
  applyUpdate({ ...base, status: 'running', line: 'b', progress: 0.5 });
  const job = useJobsStore.getState().jobs['j1'];
  expect(job?.log).toEqual(['a', 'b']);
  expect(job?.progress).toBe(0.5);
  expect(useJobsStore.getState().order).toEqual(['j1']);
});

test('waitForJob resolves when the job finishes', async () => {
  const { applyUpdate } = useJobsStore.getState();
  applyUpdate({ ...base, status: 'running', line: null });
  const pending = waitForJob('j1');
  applyUpdate({ ...base, status: 'succeeded', progress: 1, line: null });
  await expect(pending).resolves.toMatchObject({ status: 'succeeded' });
});

test('waitForJob rejects with a timeout error when the job never finishes', async () => {
  vi.useFakeTimers();
  try {
    useJobsStore.getState().applyUpdate({ ...base, id: 'never', status: 'running', line: null });
    const pending = waitForJob('never', 1000);
    const assertion = expect(pending).rejects.toMatchObject({ kind: 'timeout' });
    await vi.advanceTimersByTimeAsync(1000);
    await assertion;
  } finally {
    vi.useRealTimers();
  }
});

test('a pending waitForJob is cancelled on unmount and never resolves afterwards', async () => {
  vi.useFakeTimers();
  try {
    const { applyUpdate } = useJobsStore.getState();
    applyUpdate({ ...base, id: 'j2', status: 'running', line: null });
    const pending = waitForJob('j2');
    expect(vi.getTimerCount()).toBe(1);

    // What the application's root cleanup runs when the tree that started the wait goes away.
    cancelJobWaits();

    await expect(pending).rejects.toMatchObject({ kind: 'cancelled' });
    // The half-hour timeout dies with it: no timer may outlive the tree that armed it.
    expect(vi.getTimerCount()).toBe(0);

    const settled = vi.fn();
    void pending.then(settled, () => undefined);
    applyUpdate({ ...base, id: 'j2', status: 'succeeded', progress: 1, line: null });
    await vi.advanceTimersByTimeAsync(30 * 60_000);
    // The job finishing later must not wake a wait nobody is holding any more.
    expect(settled).not.toHaveBeenCalled();
  } finally {
    vi.useRealTimers();
  }
});

test('what the store itself says about a wait is in the chosen language', async () => {
  vi.useFakeTimers();
  setLanguage('en');
  try {
    const missing = expect(waitForJob('gone', 1000)).rejects.toMatchObject({ kind: 'notFound', message: 'Job not found' });
    await vi.advanceTimersByTimeAsync(1000);
    await missing;
  } finally {
    setLanguage('tr');
    vi.useRealTimers();
  }
});
