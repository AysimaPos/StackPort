import { tr } from './tr';
import { en } from './en';
import { t, setLanguage } from './index';

test('every key has a non-empty translation in both languages', () => {
  for (const key of Object.keys(tr) as Array<keyof typeof tr>) {
    expect(tr[key].length).toBeGreaterThan(0);
    expect(en[key].length).toBeGreaterThan(0);
  }
});

test('interpolates variables and switches language', () => {
  setLanguage('tr');
  expect(t('toast.installStarted', { name: 'PHP 8.4.24' })).toContain('PHP 8.4.24');
  setLanguage('en');
  expect(t('common.install')).toBe('Install');
  setLanguage('tr');
});

test('the custom http hint names every directive the nginx form already manages', () => {
  // nginx rejects the whole http block when one of these is repeated in custom/http.conf.
  for (const dict of [tr, en])
    for (const directive of ['worker_processes', 'client_max_body_size', 'gzip', 'keepalive_timeout'])
      expect(dict['nginx.customHint']).toContain(directive);
});

test('tr and en define exactly the same keys', () => {
  expect(Object.keys(en).sort()).toEqual(Object.keys(tr).sort());
});

test('every placeholder in a Turkish message also appears in its English twin', () => {
  const placeholders = (s: string): string[] => Array.from(s.matchAll(/\{(\w+)\}/g), (m) => m[1] ?? '').sort();
  for (const key of Object.keys(tr) as Array<keyof typeof tr>) {
    expect(placeholders(en[key])).toEqual(placeholders(tr[key]));
  }
});
