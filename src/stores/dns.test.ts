import { mockIPC } from '@tauri-apps/api/mocks';
import { useDnsStore } from './dns';
import type { DnsView, ServiceStatus } from '../types';

const service: ServiceStatus = {
  id: 'dns',
  name: 'DNS',
  kind: 'dns',
  version: null,
  state: 'running',
  pid: 99,
  startedAt: null,
  message: null,
  error: null,
  autostart: true,
  endpoint: '127.0.0.1:35353',
  restarts: 0,
  supportsReload: false,
};

const view: DnsView = {
  service,
  port: 35353,
  tlds: [{ tld: 'test', resolver: { state: 'ok' } }],
  resolverDir: '/Applications/StackPort/config/resolver',
  resolverContent: 'nameserver 127.0.0.1\nport 35353\n',
};

beforeEach(() => useDnsStore.setState({ view: null, loading: false, saving: false, test: null }));

test('load populates the view from dns_status', async () => {
  mockIPC((cmd) => (cmd === 'dns_status' ? view : undefined));
  await useDnsStore.getState().load();
  expect(useDnsStore.getState().view?.port).toBe(35353);
});

test('installResolvers, addTld and removeTld send the right argument objects and replace the view', async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'dns_install_resolvers')
      return { ...view, tlds: [{ tld: 'test', resolver: { state: 'ok' } }] };
    if (cmd === 'dns_add_tld')
      return {
        ...view,
        tlds: [...view.tlds, { tld: (args as { tld: string }).tld, resolver: { state: 'ok' } }],
      };
    if (cmd === 'dns_remove_tld') return { ...view, tlds: [] };
    return undefined;
  });
  useDnsStore.setState({ view });

  await useDnsStore.getState().installResolvers();
  expect(calls[0]).toEqual(['dns_install_resolvers', {}]);

  await useDnsStore.getState().addTld('localdev');
  expect(calls[1]).toEqual(['dns_add_tld', { tld: 'localdev' }]);
  expect(useDnsStore.getState().view?.tlds.map((t) => t.tld)).toEqual(['test', 'localdev']);

  await useDnsStore.getState().removeTld('localdev');
  expect(calls[2]).toEqual(['dns_remove_tld', { tld: 'localdev' }]);
  expect(useDnsStore.getState().view?.tlds).toEqual([]);
});

test('saving is true during a mutating call and false again after a rejection, leaving the view untouched', async () => {
  let rejectAdd: (e: unknown) => void = () => undefined;
  mockIPC((cmd) =>
    cmd === 'dns_add_tld'
      ? new Promise((_resolve, reject) => {
          rejectAdd = reject;
        })
      : undefined,
  );
  useDnsStore.setState({ view });
  const pending = useDnsStore.getState().addTld('localdev');
  expect(useDnsStore.getState().saving).toBe(true);
  rejectAdd({ kind: 'adminCancelled', message: 'Yönetici izni verilmedi' });
  await expect(pending).rejects.toMatchObject({ kind: 'adminCancelled' });
  expect(useDnsStore.getState().saving).toBe(false);
  expect(useDnsStore.getState().view).toBe(view);
});

test('runTest sends the host and stores the result', async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    return { host: 'stackport.test', serverAnswers: true, systemResolves: false };
  });
  const result = await useDnsStore.getState().runTest('stackport.test');
  expect(calls).toEqual([['dns_test', { host: 'stackport.test' }]]);
  expect(result.systemResolves).toBe(false);
  expect(useDnsStore.getState().test).toEqual(result);
});
