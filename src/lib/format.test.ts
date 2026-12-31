import { afterEach, expect, test } from 'vitest';
import { setLanguage } from '../i18n';
import { formatDate, formatDateTime } from './format';

afterEach(() => setLanguage('tr'));

// What the backend really sends (`to_rfc3339`), not a hand-shortened date.
const EXPIRES = '2036-12-27T12:14:18+00:00';

test('a date is written out in the language of the app, not of the system', () => {
  expect(formatDate(EXPIRES)).toBe('27 Aralık 2036');
  expect(formatDateTime('2036-12-27T18:14:18')).toBe('27 Aralık 2036 18:14');
  setLanguage('en');
  expect(formatDate(EXPIRES)).toBe('27 December 2036');
});

test('a value that is no date is shown as it came', () => {
  expect(formatDate('bilinmiyor')).toBe('bilinmiyor');
  expect(formatDateTime('bilinmiyor')).toBe('bilinmiyor');
});
