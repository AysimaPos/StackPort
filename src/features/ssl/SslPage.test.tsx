import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ToastHost } from '../../components/Toast/ToastHost';
import { useSslStore } from '../../stores/ssl';
import { useToasts } from '../../stores/toasts';
import { firefoxRemoveOutcome } from './firefoxRemoveOutcome';
import { SslPage } from './SslPage';
import { ca, mock, view } from './SslPage.fixtures';
import { stubConfirm } from '../../test/confirm';

beforeEach(() => {
  useSslStore.setState({ view: null, loading: false, saving: false });
  useToasts.setState({ toasts: [] });
});

test('without a CA the page offers to create and trust it', async () => {
  const calls = mock(
    { ssl_trust_ca: () => ({ ...view, trusted: true }) },
    { ...view, ca: null, trusted: false },
  );
  render(
    <>
      <SslPage />
      <ToastHost />
    </>,
  );
  expect(await screen.findByText('CA henüz üretilmedi')).toBeInTheDocument();
  expect(
    screen.getByText('İlk güven adımında üretilir; hiçbir şey internete gönderilmez.'),
  ).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: "CA'yı oluştur ve güven" }));
  await waitFor(() => expect(calls.some(([c]) => c === 'ssl_trust_ca')).toBe(true));
  expect(await screen.findByText('CA artık güvenilir')).toBeInTheDocument();
});

test('an untrusted CA shows the warn badge, the trust button and the fingerprint grouped in pairs', async () => {
  mock({}, { ...view, trusted: false });
  render(<SslPage />);
  expect(await screen.findByText('Güvenilmiyor')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: "Keychain'de güven" })).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Güveni kaldır' })).not.toBeInTheDocument();
  expect(screen.getByText('AA:BB:CC:DD:EE:FF:00:11:22:33:44:55:66:77:88:99')).toBeInTheDocument();
});

test('clicking "Keychain\'de güven" on an already-created but untrusted CA invokes ssl_trust_ca', async () => {
  const calls = mock({ ssl_trust_ca: () => ({ ...view, trusted: true }) }, { ...view, trusted: false });
  render(
    <>
      <SslPage />
      <ToastHost />
    </>,
  );
  await userEvent.click(await screen.findByRole('button', { name: "Keychain'de güven" }));
  await waitFor(() => expect(calls.some(([c]) => c === 'ssl_trust_ca')).toBe(true));
});

test('a trusted CA shows the ok badge and an untrust button that confirms first', async () => {
  const calls = mock({ ssl_untrust_ca: () => ({ ...view, trusted: false }) }, { ...view, trusted: true });
  render(
    <>
      <SslPage />
      <ToastHost />
    </>,
  );
  expect(await screen.findByText('macOS güveniyor')).toBeInTheDocument();
  const confirm = stubConfirm(false);
  await userEvent.click(screen.getByRole('button', { name: 'Güveni kaldır' }));
  expect(confirm).toHaveBeenCalledWith(
    "CA'nın keychain güveni kaldırılsın mı? Tarayıcılar HTTPS adreslerde uyarı gösterir.",
  );
  expect(calls.some(([c]) => c === 'ssl_untrust_ca')).toBe(false);

  confirm.mockReturnValue(true);
  await userEvent.click(screen.getByRole('button', { name: 'Güveni kaldır' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'ssl_untrust_ca')).toBe(true));
  expect(await screen.findByText('CA güveni kaldırıldı')).toBeInTheDocument();
});

test('regenerating the CA confirms first and does nothing when declined', async () => {
  const calls = mock(
    { ssl_regenerate_ca: () => ({ ...view, ca: { ...ca, fingerprint: 'fresh0102030405' } }) },
    { ...view, trusted: true },
  );
  render(
    <>
      <SslPage />
      <ToastHost />
    </>,
  );
  await screen.findByText('macOS güveniyor');
  const confirm = stubConfirm(false);
  await userEvent.click(screen.getByRole('button', { name: "CA'yı yeniden üret" }));
  expect(confirm).toHaveBeenCalledWith(
    'CA yeniden üretilsin mi? Tüm sertifikalar yeniden yazılır ve güven adımını tekrarlaman gerekir.',
  );
  expect(calls.some(([c]) => c === 'ssl_regenerate_ca')).toBe(false);

  confirm.mockReturnValue(true);
  await userEvent.click(screen.getByRole('button', { name: "CA'yı yeniden üret" }));
  await waitFor(() => expect(calls.some(([c]) => c === 'ssl_regenerate_ca')).toBe(true));
  expect(await screen.findByText('Yeni CA üretildi; güven adımını tekrarla')).toBeInTheDocument();
});

test('Firefox: not installed shows no buttons', async () => {
  mock({}, { ...view, firefox: { installed: false, enterpriseEnabled: false, caInstalled: false } });
  render(<SslPage />);
  expect(await screen.findByText('Firefox kurulu değil')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: "Firefox'a tanıt" })).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: "Policy'yi kaldır" })).not.toBeInTheDocument();
});

test('Firefox: installed but not applied offers to apply the policy', async () => {
  const calls = mock(
    {
      ssl_apply_firefox_policy: () => ({
        ...view,
        firefox: { installed: true, enterpriseEnabled: true, caInstalled: true },
      }),
    },
    { ...view, firefox: { installed: true, enterpriseEnabled: false, caInstalled: false } },
  );
  render(
    <>
      <SslPage />
      <ToastHost />
    </>,
  );
  expect(await screen.findByText('Policy uygulanmamış')).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: "Firefox'a tanıt" }));
  await waitFor(() => expect(calls.some(([c]) => c === 'ssl_apply_firefox_policy')).toBe(true));
  expect(await screen.findByText("Firefox policy'si yazıldı; Firefox'u yeniden başlat")).toBeInTheDocument();
});

test('Firefox: enterprise policy already on but the CA missing still offers to apply, not remove (I2 mismatch)', async () => {
  const calls = mock(
    {
      ssl_apply_firefox_policy: () => ({
        ...view,
        firefox: { installed: true, enterpriseEnabled: true, caInstalled: true },
      }),
    },
    { ...view, firefox: { installed: true, enterpriseEnabled: true, caInstalled: false } },
  );
  render(
    <>
      <SslPage />
      <ToastHost />
    </>,
  );
  expect(await screen.findByText('Policy uygulanmamış')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: "Policy'yi kaldır" })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: "Firefox'a tanıt" }));
  await waitFor(() => expect(calls.some(([c]) => c === 'ssl_apply_firefox_policy')).toBe(true));
});

test('Firefox: applied offers to remove the policy', async () => {
  const calls = mock(
    {
      ssl_remove_firefox_policy: () => ({
        ...view,
        firefox: { installed: true, enterpriseEnabled: false, caInstalled: true },
      }),
    },
    { ...view, firefox: { installed: true, enterpriseEnabled: true, caInstalled: true } },
  );
  render(
    <>
      <SslPage />
      <ToastHost />
    </>,
  );
  expect(await screen.findByText('Policy uygulanmış')).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: "Policy'yi kaldır" }));
  await waitFor(() => expect(calls.some(([c]) => c === 'ssl_remove_firefox_policy')).toBe(true));
  expect(await screen.findByText("Firefox policy'si kaldırıldı")).toBeInTheDocument();
});

test('a cancelled rejection shows a warning toast rather than a failure banner, and changes nothing', async () => {
  const calls = mock(
    { ssl_trust_ca: () => Promise.reject({ kind: 'cancelled', message: 'Keychain penceresi kapatıldı' }) },
    { ...view, ca: null, trusted: false },
  );
  render(
    <>
      <SslPage />
      <ToastHost />
    </>,
  );
  await userEvent.click(await screen.findByRole('button', { name: "CA'yı oluştur ve güven" }));
  const toast = await screen.findByText('Keychain penceresi kapatıldı');
  expect(toast.closest('[role="status"]')).toHaveClass('warn');
  expect(toast.closest('[role="status"]')).not.toHaveClass('danger');
  expect(screen.getByText('CA henüz üretilmedi')).toBeInTheDocument();
  // The CA may have been created on disk before the keychain dialog was dismissed, so a cancelled
  // trust must be followed by a fresh status fetch rather than trusting the pre-call view forever.
  await waitFor(() => expect(calls.filter(([c]) => c === 'ssl_status').length).toBeGreaterThanOrEqual(2));
});

test('firefoxRemoveOutcome reports an actual removal when the CA was installed before the call', () => {
  expect(firefoxRemoveOutcome(true)).toEqual({ title: "Firefox policy'si kaldırıldı", tone: 'ok' });
});

test('firefoxRemoveOutcome reports honestly when there was nothing to remove before the call', () => {
  expect(firefoxRemoveOutcome(false)).toEqual({
    title: "Kaldırılacak bir Firefox policy'si yoktu",
    tone: 'info',
  });
});
