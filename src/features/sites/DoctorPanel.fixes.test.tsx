import { screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { emit } from '@tauri-apps/api/event';
import { EVENTS } from '../../lib/events';
import { useJobsStore } from '../../stores/jobs';
import { useSitesStore } from '../../stores/sites';
import { useToasts } from '../../stores/toasts';
import type { JobUpdate } from '../../types';
import {
  doctorCalls,
  envFinding,
  finding,
  mock,
  openDoctor,
  originalClipboard,
  reportOf,
} from './DoctorPanel.fixtures';

beforeEach(() => {
  useSitesStore.setState({ view: null, loading: false, saving: false, reports: {} });
  useJobsStore.setState({ jobs: {}, order: [] });
  useToasts.setState({ toasts: [] });
});

afterEach(() => {
  Object.assign(navigator, { clipboard: originalClipboard });
});

const jobUpdate = (over: Partial<JobUpdate>): JobUpdate => ({
  id: 'j1',
  kind: 'site-fix',
  title: 'shop.test: php artisan key:generate',
  status: 'running',
  progress: null,
  message: null,
  error: null,
  line: null,
  ...over,
});

test('clicking a fix invokes sites_doctor_fix with the check id', async () => {
  const calls = mock({
    sites_doctor_fix: () => ({ report: reportOf([]), jobId: null, command: null }),
  });
  await openDoctor();
  await userEvent.click(await screen.findByRole('button', { name: 'Düzelt' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'sites_doctor_fix')).toBe(true));
  expect(calls.find(([c]) => c === 'sites_doctor_fix')).toEqual([
    'sites_doctor_fix',
    { id: 'shop', check: 'env' },
  ]);
  expect(await screen.findByText('Düzeltildi')).toBeInTheDocument();
});

test('a fix that returns a jobId shows the running text and re-runs the doctor when the job finishes', async () => {
  const calls = mock({
    // The report a job fix comes back with is the PRE-fix one: it must never read as the outcome.
    sites_doctor_fix: () => ({ report: reportOf([envFinding]), jobId: 'j1', command: null }),
  });
  await openDoctor();
  await waitFor(() => expect(doctorCalls(calls)).toBe(1));
  await userEvent.click(await screen.findByRole('button', { name: 'Düzelt' }));
  expect(await screen.findByText('Çalışıyor. İşler panelinden takip edebilirsin.')).toBeInTheDocument();
  await emit(EVENTS.jobUpdate, jobUpdate({ status: 'succeeded', progress: 1 }));
  await waitFor(() => expect(doctorCalls(calls)).toBeGreaterThan(1));
});

test('a failed job shows the error and still re-runs the doctor', async () => {
  const calls = mock({
    sites_doctor_fix: () => ({ report: reportOf([envFinding]), jobId: 'j1', command: null }),
  });
  await openDoctor();
  await waitFor(() => expect(doctorCalls(calls)).toBe(1));
  await userEvent.click(await screen.findByRole('button', { name: 'Düzelt' }));
  await screen.findByText('Çalışıyor. İşler panelinden takip edebilirsin.');
  await emit(
    EVENTS.jobUpdate,
    jobUpdate({
      status: 'failed',
      error: { kind: 'processFailed', message: 'composer install başarısız', hint: 'Ağı kontrol et' },
    }),
  );
  expect(await screen.findByText('composer install başarısız')).toBeInTheDocument();
  await waitFor(() => expect(doctorCalls(calls)).toBeGreaterThan(1));
});

test('a fix in flight disables every other fix button until the job ends', async () => {
  const twoFixables = reportOf([
    envFinding,
    finding({ check: 'appKey', severity: 'error', title: 'APP_KEY yok', fixable: true }),
  ]);
  const calls = mock(
    { sites_doctor_fix: () => ({ report: twoFixables, jobId: 'j1', command: null }) },
    twoFixables,
  );
  await openDoctor();
  expect(await screen.findAllByRole('button', { name: 'Düzelt' })).toHaveLength(2);
  await userEvent.click(screen.getAllByRole('button', { name: 'Düzelt' })[0]!);
  expect(await screen.findByText('Çalışıyor. İşler panelinden takip edebilirsin.')).toBeInTheDocument();
  // The other fixable row must not be able to start a second job for the same site.
  const other = screen.getByRole('button', { name: 'Düzelt' });
  expect(other).toBeDisabled();
  await userEvent.click(other);
  expect(calls.filter(([c]) => c === 'sites_doctor_fix')).toHaveLength(1);
  await emit(EVENTS.jobUpdate, jobUpdate({ status: 'succeeded', progress: 1 }));
  await waitFor(() => expect(doctorCalls(calls)).toBeGreaterThan(1));
  await waitFor(() => expect(screen.getAllByRole('button', { name: 'Düzelt' })[0]).toBeEnabled());
});
