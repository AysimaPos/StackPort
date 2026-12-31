import { mockIPC } from '@tauri-apps/api/mocks';
import type { CertInfo, SiteCert, SslView } from '../../types';

export const ca: CertInfo = {
  subject: 'StackPort Local CA',
  notAfter: '2036-09-10T12:14:18+00:00',
  daysLeft: 3649,
  fingerprint: 'aabbccddeeff00112233445566778899',
  sans: [],
};

export const view: SslView = {
  ca,
  caPath: '/Applications/StackPort/ssl/ca/stackport-ca.pem',
  trusted: false,
  defaultCert: {
    subject: 'localhost',
    notAfter: '2027-10-01T12:14:18+00:00',
    daysLeft: 380,
    fingerprint: 'ffeeddccbbaa00112233',
    sans: ['localhost', 'phpmyadmin.localhost', 'phpmyadmin.test'],
  },
  firefox: { installed: true, enterpriseEnabled: false, caInstalled: false },
  httpsPort: 443,
  httpsActive: true,
  siteCerts: [],
};

export const siteCerts: SiteCert[] = [
  {
    siteId: 'shop',
    domain: 'shop.test',
    sans: ['shop.test', '*.shop.test'],
    notAfter: '2027-01-01T12:14:18+00:00',
    daysLeft: 120,
  },
  {
    siteId: 'blog',
    domain: 'blog.test',
    sans: ['blog.test', '*.blog.test'],
    notAfter: '2026-10-01T12:14:18+00:00',
    daysLeft: 12,
  },
];

export type Handler = (args: unknown) => unknown;

export function mock(handlers: Record<string, Handler>, current: SslView = view) {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'ssl_status') return current;
    return handlers[cmd]?.(args);
  });
  return calls;
}
