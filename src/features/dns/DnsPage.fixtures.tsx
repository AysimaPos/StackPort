import { mockIPC } from '@tauri-apps/api/mocks';
import type { DnsView, ServiceStatus } from '../../types';

export const dnsService: ServiceStatus = {
  id: 'dns',
  name: 'DNS',
  kind: 'dns',
  version: null,
  state: 'running',
  pid: 55,
  startedAt: null,
  message: null,
  error: null,
  autostart: true,
  endpoint: '127.0.0.1:35353',
  restarts: 0,
  supportsReload: false,
};

export const view: DnsView = {
  service: dnsService,
  port: 35353,
  tlds: [
    { tld: 'test', resolver: { state: 'ok' } },
    { tld: 'localdev', resolver: { state: 'missing' } },
  ],
  resolverDir: '/Applications/StackPort/config/resolver',
  resolverContent: 'nameserver 127.0.0.1\nport 35353\n',
};

export type Handler = (args: unknown) => unknown;

export function mock(handlers: Record<string, Handler>, current: DnsView = view) {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'dns_status') return current;
    if (cmd === 'services_list') return [current.service];
    return handlers[cmd]?.(args);
  });
  return calls;
}
