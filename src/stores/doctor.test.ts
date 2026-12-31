import { mockIPC } from '@tauri-apps/api/mocks';
import { useDoctorStore } from './doctor';
import type { SystemDoctorFinding, SystemDoctorReport } from '../types';

const resolverMissing: SystemDoctorFinding = {
  id: 'resolverMissing',
  key: 'test',
  severity: 'warn',
  title: '.test alan adları çözülmüyor',
  detail: '/etc/resolver/test yok',
  fix: 'installResolvers',
  needsAdmin: true,
  command: null,
  link: '/dns',
};

const allGood: SystemDoctorFinding = {
  id: 'allGood',
  key: null,
  severity: 'ok',
  title: 'Her şey yolunda',
  detail: 'Kontrol edilen her şey çalışıyor',
  fix: null,
  needsAdmin: false,
  command: null,
  link: null,
};

const report = (findings: SystemDoctorFinding[], checkedAt: string): SystemDoctorReport => ({
  findings,
  counts: {
    ok: findings.filter((f) => f.severity === 'ok').length,
    info: findings.filter((f) => f.severity === 'info').length,
    warn: findings.filter((f) => f.severity === 'warn').length,
    error: findings.filter((f) => f.severity === 'error').length,
  },
  checkedAt,
});

const first = report([resolverMissing], '2026-09-18T10:00:00+03:00');
const fixed = report([allGood], '2026-09-18T10:01:00+03:00');

beforeEach(() => useDoctorStore.setState({ report: null, loading: false, fixing: null }));

test('run stores the report', async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    return cmd === 'doctor_run' ? first : undefined;
  });
  await useDoctorStore.getState().run();
  expect(calls).toEqual([['doctor_run', {}]]);
  expect(useDoctorStore.getState().report?.findings[0]?.id).toBe('resolverMissing');
  expect(useDoctorStore.getState().report?.counts.warn).toBe(1);
  expect(useDoctorStore.getState().loading).toBe(false);
});

test('fix sends the fix id and the key and stores the fresh report', async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    return cmd === 'doctor_fix' ? fixed : undefined;
  });
  useDoctorStore.setState({ report: first });
  await useDoctorStore.getState().fix('trustCa', null);
  expect(calls).toEqual([['doctor_fix', { fix: 'trustCa', key: null }]]);
  expect(useDoctorStore.getState().report).toEqual(fixed);
  expect(useDoctorStore.getState().fixing).toBeNull();
});

test('fixing is cleared after a rejection and the old report stays', async () => {
  let rejectFix: (e: unknown) => void = () => undefined;
  mockIPC((cmd) =>
    cmd === 'doctor_fix'
      ? new Promise((_resolve, reject) => {
          rejectFix = reject;
        })
      : undefined,
  );
  useDoctorStore.setState({ report: first });
  const inFlight = useDoctorStore.getState().fix('installResolvers', 'test');
  // The subject travels with the fix: two orphan processes share `fix: 'stopProcess'` and differ
  // only by `key`, so a row must be able to ask "is it MINE that is running?".
  expect(useDoctorStore.getState().fixing).toEqual({ fix: 'installResolvers', key: 'test' });
  rejectFix({ kind: 'adminCancelled', message: 'Yönetici izni verilmedi' });
  await expect(inFlight).rejects.toMatchObject({ kind: 'adminCancelled' });
  expect(useDoctorStore.getState().fixing).toBeNull();
  expect(useDoctorStore.getState().report).toBe(first);
});

// Both actions write `report`, and the slower call wins: a scan started before a fix landed would
// replace the fresh post-fix picture with the one the machine had *before* the repair.
test('a run started while a fix is in flight is a no-op', async () => {
  const calls: Array<[string, unknown]> = [];
  let answerFix: (report: unknown) => void = () => undefined;
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'doctor_fix')
      return new Promise((resolve) => {
        answerFix = resolve;
      });
    return cmd === 'doctor_run' ? first : undefined;
  });
  const inFlight = useDoctorStore.getState().fix('trustCa', null);
  await useDoctorStore.getState().run();
  expect(calls.filter(([c]) => c === 'doctor_run')).toHaveLength(0);
  answerFix(fixed);
  await inFlight;
  expect(useDoctorStore.getState().report).toEqual(fixed);
});

test('a fix started while a run is in flight is a no-op', async () => {
  const calls: Array<[string, unknown]> = [];
  let answerRun: (report: unknown) => void = () => undefined;
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'doctor_run')
      return new Promise((resolve) => {
        answerRun = resolve;
      });
    return undefined;
  });
  const inFlight = useDoctorStore.getState().run();
  await useDoctorStore.getState().fix('trustCa', null);
  expect(calls.filter(([c]) => c === 'doctor_fix')).toHaveLength(0);
  answerRun(first);
  await inFlight;
  expect(useDoctorStore.getState().report).toEqual(first);
});
