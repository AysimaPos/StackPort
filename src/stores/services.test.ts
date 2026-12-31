import { mockIPC } from '@tauri-apps/api/mocks';
import { useServicesStore } from './services';
import type { ServiceStatus } from '../types';

const svc = (id: string, state: ServiceStatus['state']): ServiceStatus => ({
  id,
  name: id,
  kind: 'fake',
  version: null,
  state,
  pid: null,
  startedAt: null,
  message: null,
  error: null,
  autostart: false,
  endpoint: null,
  restarts: 0,
  supportsReload: true,
});

beforeEach(() => useServicesStore.setState({ byId: {}, order: [], busy: {} }));

test('refresh keeps backend order and apply updates in place', async () => {
  mockIPC((cmd) =>
    cmd === 'services_list' ? [svc('php-8.4', 'running'), svc('nginx', 'stopped')] : undefined,
  );
  await useServicesStore.getState().refresh();
  expect(useServicesStore.getState().order).toEqual(['php-8.4', 'nginx']);
  useServicesStore.getState().apply(svc('nginx', 'starting'));
  expect(useServicesStore.getState().byId['nginx']?.state).toBe('starting');
  expect(useServicesStore.getState().order).toEqual(['php-8.4', 'nginx']);
  useServicesStore.getState().apply(svc('mysql-8.4', 'stopped'));
  expect(useServicesStore.getState().order).toEqual(['php-8.4', 'nginx', 'mysql-8.4']);
});

test('start marks the service busy until the command settles', async () => {
  let resolveStart: (v: ServiceStatus) => void = () => undefined;
  mockIPC((cmd) =>
    cmd === 'services_start'
      ? new Promise<ServiceStatus>((r) => {
          resolveStart = r;
        })
      : undefined,
  );
  const pending = useServicesStore.getState().start('nginx');
  expect(useServicesStore.getState().busy['nginx']).toBe(true);
  resolveStart(svc('nginx', 'running'));
  await pending;
  expect(useServicesStore.getState().busy['nginx']).toBeFalsy();
  expect(useServicesStore.getState().byId['nginx']?.state).toBe('running');
});

test('withBusy clears the busy flag after a rejection and rethrows', async () => {
  mockIPC((cmd) =>
    cmd === 'services_start'
      ? Promise.reject({ kind: 'processFailed', message: 'Nginx başlatılamadı' })
      : undefined,
  );

  await expect(useServicesStore.getState().start('nginx')).rejects.toMatchObject({
    message: 'Nginx başlatılamadı',
  });

  // A card whose action failed must become clickable again, not stay spinning forever.
  expect(useServicesStore.getState().busy['nginx']).toBeFalsy();
});

test('a push mid-refresh keeps its own id and still lands the rest of the list', async () => {
  let resolveList: (v: ServiceStatus[]) => void = () => undefined;
  mockIPC((cmd) =>
    cmd === 'services_list'
      ? new Promise<ServiceStatus[]>((r) => {
          resolveList = r;
        })
      : undefined,
  );

  const pending = useServicesStore.getState().refresh();
  useServicesStore.getState().apply(svc('nginx', 'running'));
  resolveList([
    svc('nginx', 'stopped'),
    svc('php-8.4', 'running'),
    svc('mysql-8.4', 'stopped'),
    svc('phpmyadmin', 'stopped'),
  ]);
  await pending;

  // The push is newer than the snapshot for its own id — and only for its own id. Dropping the
  // whole list instead would leave the dashboard rendering one tile out of four at boot.
  expect(useServicesStore.getState().byId['nginx']?.state).toBe('running');
  expect(useServicesStore.getState().order).toEqual(['nginx', 'php-8.4', 'mysql-8.4', 'phpmyadmin']);
  expect(useServicesStore.getState().byId['php-8.4']?.state).toBe('running');
  expect(useServicesStore.getState().byId['mysql-8.4']?.state).toBe('stopped');
});

test('a start that landed during a refresh is not re-stamped by the older list', async () => {
  let resolveList: (v: ServiceStatus[]) => void = () => undefined;
  mockIPC((cmd) => {
    if (cmd === 'services_list')
      return new Promise<ServiceStatus[]>((r) => {
        resolveList = r;
      });
    if (cmd === 'services_start') return svc('nginx', 'running');
    return undefined;
  });

  const pending = useServicesStore.getState().refresh();
  await useServicesStore.getState().start('nginx');
  resolveList([svc('nginx', 'stopped'), svc('php-8.4', 'stopped')]);
  await pending;

  // The command's own answer is newer than a list that was already in flight when it was sent.
  expect(useServicesStore.getState().byId['nginx']?.state).toBe('running');
  expect(useServicesStore.getState().byId['php-8.4']?.state).toBe('stopped');
});

test('a push that names a service the list does not carry is still shown', async () => {
  let resolveList: (v: ServiceStatus[]) => void = () => undefined;
  mockIPC((cmd) =>
    cmd === 'services_list'
      ? new Promise<ServiceStatus[]>((r) => {
          resolveList = r;
        })
      : undefined,
  );

  const pending = useServicesStore.getState().refresh();
  useServicesStore.getState().apply(svc('php-8.3', 'starting'));
  resolveList([svc('nginx', 'stopped')]);
  await pending;

  expect(useServicesStore.getState().order).toEqual(['nginx', 'php-8.3']);
  expect(useServicesStore.getState().byId['php-8.3']?.state).toBe('starting');
});
