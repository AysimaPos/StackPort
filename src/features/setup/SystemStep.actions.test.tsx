import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useDnsStore } from '../../stores/dns';
import { useSettingsStore } from '../../stores/settings';
import { useSetupStore } from '../../stores/setup';
import { useSslStore } from '../../stores/ssl';
import { useToasts } from '../../stores/toasts';
import { SystemStep } from './SystemStep';
import { dnsView, mock, settingsView, setupInfo, sslView } from './SystemStep.fixtures';

beforeEach(() => {
  useDnsStore.setState({ view: null, loading: false, saving: false, test: null });
  useSslStore.setState({ view: null, loading: false, saving: false });
  useSetupStore.setState({ info: setupInfo });
  useSettingsStore.setState({
    config: null,
    view: null,
    saving: false,
    pending: [],
    uninstallResults: [],
  });
  useToasts.setState({ toasts: [] });
});

test('the DNS action installs the resolver and then shows it is done', async () => {
  const calls = mock({
    dns_install_resolvers: () => ({ ...dnsView, tlds: [{ tld: 'test', resolver: { state: 'ok' } }] }),
  });
  render(<SystemStep onNext={vi.fn()} />);
  const install = await screen.findByRole('button', { name: 'Çözümleyiciyi kur' });
  await userEvent.click(install);
  await waitFor(() => expect(calls.some(([c]) => c === 'dns_install_resolvers')).toBe(true));
  expect(calls.find(([c]) => c === 'dns_install_resolvers')?.[1]).toEqual({});
  expect(await screen.findByText('Kuruldu')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Çözümleyiciyi kur' })).not.toBeInTheDocument();
});

test('a resolver that is already fully installed shows done without any click', async () => {
  mock({}, { ...dnsView, tlds: [{ tld: 'test', resolver: { state: 'builtin' } }] });
  render(<SystemStep onNext={vi.fn()} />);
  expect(await screen.findByText('Kuruldu')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Çözümleyiciyi kur' })).not.toBeInTheDocument();
});

test('a cancelled admin prompt shows the backend message and the skip hint inline, and Devam still advances', async () => {
  mock({
    dns_install_resolvers: () =>
      Promise.reject({ kind: 'adminCancelled', message: 'Yönetici izni verilmedi' }),
  });
  const onNext = vi.fn();
  render(<SystemStep onNext={onNext} />);
  const install = await screen.findByRole('button', { name: 'Çözümleyiciyi kur' });
  await userEvent.click(install);
  expect(await screen.findByText('Yönetici izni verilmedi')).toBeInTheDocument();
  expect(
    screen.getByText('Atlarsan .localhost ile biten adresler kurulum gerektirmeden çalışır.'),
  ).toBeInTheDocument();
  // still on the same card — install did not silently mark it done
  expect(screen.getByRole('button', { name: 'Çözümleyiciyi kur' })).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Devam' }));
  expect(onNext).toHaveBeenCalledTimes(1);
});

test('a cancelled SSL trust reloads the view because the CA may already exist on disk', async () => {
  const calls = mock({
    ssl_trust_ca: () => Promise.reject({ kind: 'cancelled', message: 'Keychain penceresi kapatıldı' }),
  });
  render(<SystemStep onNext={vi.fn()} />);
  const trustBtn = await screen.findByRole('button', { name: "CA'yı oluştur ve güven" });
  await userEvent.click(trustBtn);
  await screen.findByText('Keychain penceresi kapatıldı');
  await waitFor(() => expect(calls.filter(([c]) => c === 'ssl_status').length).toBeGreaterThanOrEqual(2));
});

test('the SSL action trusts the CA and then shows it is trusted', async () => {
  const calls = mock({ ssl_trust_ca: () => ({ ...sslView, trusted: true }) });
  render(<SystemStep onNext={vi.fn()} />);
  const trustBtn = await screen.findByRole('button', { name: "CA'yı oluştur ve güven" });
  await userEvent.click(trustBtn);
  await waitFor(() => expect(calls.some(([c]) => c === 'ssl_trust_ca')).toBe(true));
  expect(await screen.findByText('Güvenilir')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: "CA'yı oluştur ve güven" })).not.toBeInTheDocument();
});

test('the Firefox action appears only when Firefox is installed and its CA import is missing', async () => {
  mock({}, dnsView, {
    ...sslView,
    firefox: { installed: true, enterpriseEnabled: false, caInstalled: false },
  });
  render(<SystemStep onNext={vi.fn()} />);
  expect(await screen.findByRole('button', { name: "Firefox'a da tanıt" })).toBeInTheDocument();
});

test('the Firefox action is hidden once its CA import already exists', async () => {
  mock({}, dnsView, {
    ...sslView,
    firefox: { installed: true, enterpriseEnabled: false, caInstalled: true },
  });
  render(<SystemStep onNext={vi.fn()} />);
  await screen.findByRole('button', { name: "CA'yı oluştur ve güven" });
  expect(screen.queryByRole('button', { name: "Firefox'a da tanıt" })).not.toBeInTheDocument();
});

test('the Firefox action is hidden when Firefox is not installed', async () => {
  mock({}, dnsView, {
    ...sslView,
    firefox: { installed: false, enterpriseEnabled: false, caInstalled: false },
  });
  render(<SystemStep onNext={vi.fn()} />);
  await screen.findByRole('button', { name: "CA'yı oluştur ve güven" });
  expect(screen.queryByRole('button', { name: "Firefox'a da tanıt" })).not.toBeInTheDocument();
});

test('clicking the Firefox action calls ssl_apply_firefox_policy', async () => {
  const calls = mock(
    {
      ssl_apply_firefox_policy: () => ({
        ...sslView,
        firefox: { installed: true, enterpriseEnabled: true, caInstalled: true },
      }),
    },
    dnsView,
    { ...sslView, firefox: { installed: true, enterpriseEnabled: false, caInstalled: false } },
  );
  render(<SystemStep onNext={vi.fn()} />);
  const firefoxBtn = await screen.findByRole('button', { name: "Firefox'a da tanıt" });
  await userEvent.click(firefoxBtn);
  await waitFor(() => expect(calls.some(([c]) => c === 'ssl_apply_firefox_policy')).toBe(true));
});

test('the PATH card offers the Settings page wording and sends settings_set_path_integration', async () => {
  const calls = mock({ settings_set_path_integration: () => settingsView });
  render(<SystemStep onNext={vi.fn()} />);
  // The file row only exists once the settings view has landed, so waiting for it is what keeps
  // the assertions off the loading placeholder this card replaces.
  expect(await screen.findByText('/Users/x/.zshrc')).toBeInTheDocument();
  expect(screen.getByText('Terminal entegrasyonu')).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: "PATH'e ekle" }));
  await waitFor(() =>
    expect(calls.filter(([c]) => c === 'settings_set_path_integration')).toEqual([
      ['settings_set_path_integration', { enabled: true }],
    ]),
  );
});
