import { mockIPC } from '@tauri-apps/api/mocks';
import { useSslStore } from './ssl';
import type { CertInfo, SiteCert, SslView } from '../types';

const ca: CertInfo = {
  subject: 'StackPort Local CA',
  notAfter: '2036-09-10T12:14:18+00:00',
  daysLeft: 3649,
  fingerprint: 'aabbccdd',
  sans: [],
};

const view: SslView = {
  ca,
  caPath: '/Applications/StackPort/ssl/ca/stackport-ca.pem',
  trusted: false,
  defaultCert: {
    subject: 'localhost',
    notAfter: '2027-10-01T12:14:18+00:00',
    daysLeft: 380,
    fingerprint: 'eeff0011',
    sans: ['localhost', 'phpmyadmin.localhost'],
  },
  firefox: { installed: true, enterpriseEnabled: false, caInstalled: false },
  httpsPort: 443,
  httpsActive: true,
  siteCerts: [],
};

beforeEach(() => useSslStore.setState({ view: null, loading: false, saving: false }));

test('load populates the view from ssl_status', async () => {
  mockIPC((cmd) => (cmd === 'ssl_status' ? view : undefined));
  await useSslStore.getState().load();
  expect(useSslStore.getState().view?.httpsPort).toBe(443);
});

test('trust, untrust, applyFirefox, removeFirefox and regenerate call the matching command and replace the view', async () => {
  const calls: string[] = [];
  mockIPC((cmd) => {
    calls.push(cmd);
    if (cmd === 'ssl_trust_ca') return { ...view, trusted: true };
    if (cmd === 'ssl_untrust_ca') return { ...view, trusted: false };
    if (cmd === 'ssl_apply_firefox_policy')
      return { ...view, firefox: { ...view.firefox, enterpriseEnabled: true } };
    if (cmd === 'ssl_remove_firefox_policy')
      return { ...view, firefox: { ...view.firefox, enterpriseEnabled: false } };
    if (cmd === 'ssl_regenerate_ca') return { ...view, ca: { ...ca, fingerprint: 'ffffffff' } };
    return undefined;
  });
  useSslStore.setState({ view });

  await useSslStore.getState().trust();
  expect(useSslStore.getState().view?.trusted).toBe(true);
  await useSslStore.getState().untrust();
  expect(useSslStore.getState().view?.trusted).toBe(false);
  await useSslStore.getState().applyFirefox();
  expect(useSslStore.getState().view?.firefox.enterpriseEnabled).toBe(true);
  await useSslStore.getState().removeFirefox();
  expect(useSslStore.getState().view?.firefox.enterpriseEnabled).toBe(false);
  await useSslStore.getState().regenerate();
  expect(useSslStore.getState().view?.ca?.fingerprint).toBe('ffffffff');

  expect(calls).toEqual([
    'ssl_trust_ca',
    'ssl_untrust_ca',
    'ssl_apply_firefox_policy',
    'ssl_remove_firefox_policy',
    'ssl_regenerate_ca',
  ]);
});

test('renewSite sends the site id and replaces the view', async () => {
  const calls: Array<[string, unknown]> = [];
  const renewedCert: SiteCert = {
    siteId: 'shop',
    domain: 'shop.test',
    sans: ['shop.test', '*.shop.test'],
    notAfter: '2027-06-01T12:14:18+00:00',
    daysLeft: 250,
  };
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'ssl_renew_site') return { ...view, siteCerts: [renewedCert] };
    return undefined;
  });
  useSslStore.setState({ view });

  await useSslStore.getState().renewSite('shop');

  expect(calls).toEqual([['ssl_renew_site', { id: 'shop' }]]);
  expect(useSslStore.getState().view?.siteCerts).toEqual([renewedCert]);
});

test('saving is true during a call and false again after a rejection, leaving the view untouched', async () => {
  let rejectTrust: (e: unknown) => void = () => undefined;
  mockIPC((cmd) =>
    cmd === 'ssl_trust_ca'
      ? new Promise((_resolve, reject) => {
          rejectTrust = reject;
        })
      : undefined,
  );
  useSslStore.setState({ view });
  const pending = useSslStore.getState().trust();
  expect(useSslStore.getState().saving).toBe(true);
  rejectTrust({ kind: 'cancelled', message: 'Vazgeçildi' });
  await expect(pending).rejects.toMatchObject({ kind: 'cancelled' });
  expect(useSslStore.getState().saving).toBe(false);
  expect(useSslStore.getState().view).toBe(view);
});
