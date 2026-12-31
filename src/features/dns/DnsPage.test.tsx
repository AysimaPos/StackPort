import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { emit } from '@tauri-apps/api/event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { EVENTS } from '../../lib/events';
import { useDnsStore } from '../../stores/dns';
import { useServicesStore } from '../../stores/services';
import { useToasts } from '../../stores/toasts';
import { DnsPage } from './DnsPage';
import { dnsService, mock, view } from './DnsPage.fixtures';

beforeEach(() => {
  useDnsStore.setState({ view: null, loading: false, saving: false, test: null });
  useServicesStore.setState({ byId: {}, order: [], busy: {} });
  useToasts.setState({ toasts: [] });
});

test('shows the server state and a badge for every TLD', async () => {
  mock({});
  render(<DnsPage />);
  expect(await screen.findByText('Çalışıyor')).toBeInTheDocument();
  expect(screen.getByText('127.0.0.1:35353')).toBeInTheDocument();
  expect(screen.getByText('.test')).toBeInTheDocument();
  expect(screen.getByText('Kurulu')).toBeInTheDocument();
  expect(screen.getByText('.localdev')).toBeInTheDocument();
  expect(screen.getByText('Eksik')).toBeInTheDocument();
});

test('the resolution test defaults the host to the first suffix and shows both answers', async () => {
  const calls = mock({
    dns_test: () => ({ host: 'stackport.test', serverAnswers: true, systemResolves: false }),
  });
  render(<DnsPage />);
  const host = await screen.findByLabelText('Alan adı');
  expect(host).toHaveValue('stackport.test');
  await userEvent.click(screen.getByRole('button', { name: 'Test et' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'dns_test')).toBe(true));
  const [, args] = calls.find(([c]) => c === 'dns_test') as [string, { host: string }];
  expect(args).toEqual({ host: 'stackport.test' });
  expect(await screen.findByText('Evet')).toBeInTheDocument();
  expect(screen.getByText('Hayır')).toBeInTheDocument();
  expect(
    screen.getByText(
      'Sunucu yanıt veriyor ama macOS çözmüyor: çözümleyici dosyası eksik olabilir ya da tarayıcının Güvenli DNS (DoH) ayarı açıktır.',
    ),
  ).toBeInTheDocument();
});

test('the resolution test explains a non-answering server', async () => {
  mock({ dns_test: () => ({ host: 'stackport.test', serverAnswers: false, systemResolves: false }) });
  render(<DnsPage />);
  await screen.findByLabelText('Alan adı');
  await userEvent.click(screen.getByRole('button', { name: 'Test et' }));
  expect(await screen.findByText('DNS sunucusu yanıt vermiyor: sunucuyu başlat.')).toBeInTheDocument();
});

test('start, stop and restart call the services store for the dns service', async () => {
  const calls = mock(
    { services_start: () => ({ ...dnsService, state: 'running' }) },
    { ...view, service: { ...dnsService, state: 'stopped' } },
  );
  render(<DnsPage />);
  await userEvent.click(await screen.findByRole('button', { name: 'Başlat' }));
  await waitFor(() =>
    expect(calls.some(([c, a]) => c === 'services_start' && (a as { id: string }).id === 'dns')).toBe(true),
  );
});

test('stop and restart call the services store for the dns service while it is running', async () => {
  const calls = mock({
    services_stop: () => ({ ...dnsService, state: 'running' }),
    services_restart: () => ({ ...dnsService, state: 'running' }),
  });
  render(<DnsPage />);
  await userEvent.click(await screen.findByRole('button', { name: 'Durdur' }));
  await waitFor(() =>
    expect(calls.some(([c, a]) => c === 'services_stop' && (a as { id: string }).id === 'dns')).toBe(true),
  );
  await userEvent.click(screen.getByRole('button', { name: 'Yeniden başlat' }));
  await waitFor(() =>
    expect(calls.some(([c, a]) => c === 'services_restart' && (a as { id: string }).id === 'dns')).toBe(true),
  );
});

test('reloads the view when a service:status event for dns arrives', async () => {
  let statusCalls = 0;
  const calls: string[] = [];
  mockIPC(
    (cmd) => {
      calls.push(cmd);
      if (cmd === 'dns_status') {
        statusCalls += 1;
        return view;
      }
      if (cmd === 'services_list') return [dnsService];
      return undefined;
    },
    { shouldMockEvents: true },
  );
  render(<DnsPage />);
  await screen.findByText('.test');
  await waitFor(() => expect(statusCalls).toBeGreaterThanOrEqual(1));
  const before = statusCalls;
  await emit(EVENTS.serviceStatus, { ...dnsService, state: 'stopped' });
  await waitFor(() => expect(statusCalls).toBeGreaterThan(before));
});
