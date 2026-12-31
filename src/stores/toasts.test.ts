import { notifyError, reportError, useToasts } from './toasts';

beforeEach(() => useToasts.setState({ toasts: [] }));

test('reportError shows a cancelled admin prompt as a warn toast with the backend message and hint', () => {
  reportError({ kind: 'adminCancelled', message: 'Yönetici izni verilmedi', hint: 'Tekrar dene' });
  const toast = useToasts.getState().toasts[0];
  expect(toast?.tone).toBe('warn');
  expect(toast?.title).toBe('Yönetici izni verilmedi');
  expect(toast?.body).toBe('Tekrar dene');
});

test('reportError shows a dismissed keychain dialog as a warn toast too', () => {
  reportError({ kind: 'cancelled', message: 'Keychain penceresi kapatıldı' });
  expect(useToasts.getState().toasts[0]?.tone).toBe('warn');
});

test('reportError shows every other error kind as a danger toast, same as notifyError', () => {
  reportError({ kind: 'io', message: 'Disk hatası' });
  expect(useToasts.getState().toasts[0]?.tone).toBe('danger');
});

test('notifyError always pushes a danger toast, unaffected by kind', () => {
  notifyError({ kind: 'adminCancelled', message: 'Yönetici izni verilmedi' });
  expect(useToasts.getState().toasts[0]?.tone).toBe('danger');
});

test('reportError shows a duplicate TLD as a warning, not a failure', () => {
  // The suffix was added between the check and the write: nothing broke, the list already says
  // what the user wanted it to say.
  reportError({ kind: 'duplicateTld', message: 'Bu uzantı zaten ekli' });
  const toast = useToasts.getState().toasts[0];
  expect(toast?.tone).toBe('warn');
  expect(toast?.title).toBe('Bu uzantı zaten ekli');
});

test('reportError shows a full disk as a danger toast with the backend message', () => {
  reportError({ kind: 'diskFull', message: 'Diskte yer kalmadı', hint: 'Yer aç ve tekrar dene' });
  const toast = useToasts.getState().toasts[0];
  expect(toast?.tone).toBe('danger');
  expect(toast?.title).toBe('Diskte yer kalmadı');
  expect(toast?.body).toBe('Yer aç ve tekrar dene');
});
