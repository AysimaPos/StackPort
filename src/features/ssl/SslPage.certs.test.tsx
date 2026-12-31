import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ToastHost } from '../../components/Toast/ToastHost';
import { useSslStore } from '../../stores/ssl';
import { useToasts } from '../../stores/toasts';
import { SslPage } from './SslPage';
import { mock, siteCerts, view } from './SslPage.fixtures';

beforeEach(() => {
  useSslStore.setState({ view: null, loading: false, saving: false });
  useToasts.setState({ toasts: [] });
});

test('the built-in certificate card lists its SANs and the HTTPS port', async () => {
  mock({});
  render(<SslPage />);
  expect(await screen.findByText('localhost, phpmyadmin.localhost, phpmyadmin.test')).toBeInTheDocument();
  expect(screen.getByText('443')).toBeInTheDocument();
});

test('the open-test button is disabled while https is not active yet', async () => {
  mock({}, { ...view, httpsActive: false });
  render(<SslPage />);
  expect(await screen.findByText('Nginx kurulu olmadığı için HTTPS henüz etkin değil')).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'https://localhost adresini aç' })).toBeDisabled();
});

test('the open-test button opens the test URL once https is active', async () => {
  const calls = mock({ system_open_url: () => undefined }, { ...view, httpsActive: true });
  render(<SslPage />);
  const openBtn = await screen.findByRole('button', { name: 'https://localhost adresini aç' });
  expect(openBtn).toBeEnabled();
  await userEvent.click(openBtn);
  await waitFor(() =>
    expect(
      calls.some(([c, a]) => c === 'system_open_url' && (a as { url: string }).url === 'https://localhost'),
    ).toBe(true),
  );
});

test('the open-test button builds its URL from a non-443 HTTPS port', async () => {
  const calls = mock({ system_open_url: () => undefined }, { ...view, httpsPort: 8443, httpsActive: true });
  render(<SslPage />);
  const openBtn = await screen.findByRole('button', {
    name: 'https://localhost:8443 adresini aç',
  });
  expect(openBtn).toBeEnabled();
  await userEvent.click(openBtn);
  await waitFor(() =>
    expect(
      calls.some(
        ([c, a]) => c === 'system_open_url' && (a as { url: string }).url === 'https://localhost:8443',
      ),
    ).toBe(true),
  );
});

test('site certificates are listed with their expiry', async () => {
  mock({}, { ...view, siteCerts });
  render(<SslPage />);
  expect(await screen.findByText('shop.test')).toBeInTheDocument();
  expect(screen.getByText('shop.test, *.shop.test')).toBeInTheDocument();
  expect(screen.getByText('1 Ocak 2027, 120 gün kaldı')).toBeInTheDocument();
  expect(screen.getByText('blog.test')).toBeInTheDocument();
});

test('a certificate under 30 days carries a warning badge', async () => {
  mock({}, { ...view, siteCerts });
  render(<SslPage />);
  const badge = await screen.findByText('12 gün kaldı');
  expect(badge).toHaveClass('warn');
});

test('renew invokes ssl_renew_site and toasts the domain', async () => {
  const calls = mock({ ssl_renew_site: () => ({ ...view, siteCerts }) }, { ...view, siteCerts });
  render(
    <>
      <SslPage />
      <ToastHost />
    </>,
  );
  const renewButtons = await screen.findAllByRole('button', { name: 'Yenile' });
  await userEvent.click(renewButtons[0]!);
  await waitFor(() =>
    expect(calls.some(([c, a]) => c === 'ssl_renew_site' && (a as { id: string }).id === 'shop')).toBe(true),
  );
  expect(await screen.findByText('shop.test sertifikası yenilendi')).toBeInTheDocument();
});

test('no site certificates shows the empty text', async () => {
  mock({});
  render(<SslPage />);
  expect(await screen.findByText('Sertifikalı site yok.')).toBeInTheDocument();
});

// Not one of the brief's four named tests, but required by the dispatch note on ssl_renew_site's
// as-built behaviour: a failed re-issue still re-renders the site back to HTTP on the backend
// before the error comes back, so the visible list has to be refreshed once even on failure.
test('a failed renew reports the error and reloads the ssl status', async () => {
  const calls = mock(
    { ssl_renew_site: () => Promise.reject({ kind: 'io', message: 'Sertifika yenilenemedi' }) },
    { ...view, siteCerts },
  );
  render(
    <>
      <SslPage />
      <ToastHost />
    </>,
  );
  const renewButtons = await screen.findAllByRole('button', { name: 'Yenile' });
  await userEvent.click(renewButtons[0]!);
  expect(await screen.findByText('Sertifika yenilenemedi')).toBeInTheDocument();
  await waitFor(() => expect(calls.filter(([c]) => c === 'ssl_status').length).toBeGreaterThanOrEqual(2));
});
