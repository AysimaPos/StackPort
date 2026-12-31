import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ToastHost } from '../../components/Toast/ToastHost';
import { useDnsStore } from '../../stores/dns';
import { useServicesStore } from '../../stores/services';
import { useToasts } from '../../stores/toasts';
import { DnsPage } from './DnsPage';
import { mock, view } from './DnsPage.fixtures';
import { stubConfirm } from '../../test/confirm';

beforeEach(() => {
  useDnsStore.setState({ view: null, loading: false, saving: false, test: null });
  useServicesStore.setState({ byId: {}, order: [], busy: {} });
  useToasts.setState({ toasts: [] });
});

test('"Çözümleyicileri kur" only appears while a row is missing or foreign, and calls dns_install_resolvers', async () => {
  const calls = mock({
    dns_install_resolvers: () => ({
      ...view,
      tlds: [
        { tld: 'test', resolver: { state: 'ok' } },
        { tld: 'localdev', resolver: { state: 'ok' } },
      ],
    }),
  });
  render(
    <>
      <DnsPage />
      <ToastHost />
    </>,
  );
  const install = await screen.findByRole('button', { name: 'Çözümleyicileri kur' });
  await userEvent.click(install);
  await waitFor(() => expect(calls.some(([c]) => c === 'dns_install_resolvers')).toBe(true));
  expect(calls.find(([c]) => c === 'dns_install_resolvers')?.[1]).toEqual({});
  expect(await screen.findByText('Çözümleyici dosyaları yazıldı')).toBeInTheDocument();
  await waitFor(() =>
    expect(screen.queryByRole('button', { name: 'Çözümleyicileri kur' })).not.toBeInTheDocument(),
  );
});

test('a fully installed set of suffixes never shows "Çözümleyicileri kur"', async () => {
  mock(
    {},
    {
      ...view,
      tlds: [{ tld: 'test', resolver: { state: 'ok' } }],
    },
  );
  render(<DnsPage />);
  await screen.findByText('.test');
  expect(screen.queryByRole('button', { name: 'Çözümleyicileri kur' })).not.toBeInTheDocument();
});

test('the add form lower-cases and strips a leading dot, and refuses reserved or invalid suffixes', async () => {
  const calls = mock({
    // Mirrors the real backend: a suffix already on the list is replaced, not duplicated.
    dns_add_tld: (args) => {
      const tld = (args as { tld: string }).tld;
      return {
        ...view,
        tlds: [...view.tlds.filter((row) => row.tld !== tld), { tld, resolver: { state: 'ok' as const } }],
      };
    },
  });
  render(
    <>
      <DnsPage />
      <ToastHost />
    </>,
  );
  const input = await screen.findByLabelText('Yeni uzantı');
  const add = screen.getByRole('button', { name: 'Ekle' });

  await userEvent.type(input, 'local');
  await userEvent.click(add);
  expect(screen.getByText("Küçük harf, rakam ve tire kullan; 'local' kullanılamaz")).toBeInTheDocument();
  expect(calls.some(([c]) => c === 'dns_add_tld')).toBe(false);

  await userEvent.clear(input);
  await userEvent.type(input, 'a_b');
  await userEvent.click(add);
  expect(calls.some(([c]) => c === 'dns_add_tld')).toBe(false);

  await userEvent.clear(input);
  await userEvent.type(input, '.LocalDev');
  await userEvent.click(add);
  await waitFor(() => expect(calls.some(([c]) => c === 'dns_add_tld')).toBe(true));
  const [, args] = calls.find(([c]) => c === 'dns_add_tld') as [string, { tld: string }];
  expect(args).toEqual({ tld: 'localdev' });
  expect(await screen.findByText('.localdev eklendi')).toBeInTheDocument();
});

test('removing a suffix asks first and does nothing when declined', async () => {
  const calls = mock({ dns_remove_tld: () => ({ ...view, tlds: [view.tlds[1]!] }) });
  render(
    <>
      <DnsPage />
      <ToastHost />
    </>,
  );
  await screen.findByText('.test');
  const confirm = stubConfirm(false);
  const removeButtons = screen.getAllByRole('button', { name: 'Kaldır' });
  await userEvent.click(removeButtons[0]!);
  expect(confirm).toHaveBeenCalledWith(
    '.test uzantısı kaldırılsın mı? Bu uzantıyla açılan adresler çalışmaz.',
  );
  expect(calls.some(([c]) => c === 'dns_remove_tld')).toBe(false);

  confirm.mockReturnValue(true);
  await userEvent.click(removeButtons[0]!);
  await waitFor(() => expect(calls.some(([c]) => c === 'dns_remove_tld')).toBe(true));
  expect(await screen.findByText('.test kaldırıldı')).toBeInTheDocument();
});

test('a foreign resolver file shows its content and the overwrite hint', async () => {
  mock(
    {},
    {
      ...view,
      tlds: [{ tld: 'test', resolver: { state: 'foreign', content: '# from Herd\nnameserver 127.0.0.1\n' } }],
    },
  );
  render(<DnsPage />);
  expect(await screen.findByText('Başka bir araç yazmış')).toBeInTheDocument();
  expect(
    screen.getByText(
      'Bu dosyayı StackPort yazmadı (Herd/Valet kalıntısı olabilir). "Çözümleyicileri kur" üzerine yazar.',
    ),
  ).toBeInTheDocument();
  expect(screen.getByText(/from Herd/)).toBeInTheDocument();
});

test('an adminCancelled rejection shows the backend message as a warning, not a failure, and leaves the suffix list unchanged', async () => {
  mock({
    dns_add_tld: () => Promise.reject({ kind: 'adminCancelled', message: 'Yönetici izni verilmedi' }),
  });
  render(
    <>
      <DnsPage />
      <ToastHost />
    </>,
  );
  const input = await screen.findByLabelText('Yeni uzantı');
  await userEvent.type(input, 'newtld');
  await userEvent.click(screen.getByRole('button', { name: 'Ekle' }));
  const toast = await screen.findByText('Yönetici izni verilmedi');
  expect(toast.closest('[role="status"]')).toHaveClass('warn');
  expect(toast.closest('[role="status"]')).not.toHaveClass('danger');
  expect(screen.getByText('.test')).toBeInTheDocument();
  expect(screen.getByText('.localdev')).toBeInTheDocument();
  expect(screen.queryByText('.newtld')).not.toBeInTheDocument();
});

test("a stale resolver file (StackPort's own, written for a different port) shows the old-port badge, hint and the install button", async () => {
  mock(
    {},
    {
      ...view,
      tlds: [{ tld: 'test', resolver: { state: 'stale', port: 5300 } }],
    },
  );
  render(<DnsPage />);
  expect(await screen.findByText('Eski port')).toBeInTheDocument();
  expect(
    screen.getByText(
      'Bu dosyayı StackPort 5300 portu için yazmış; "Çözümleyicileri kur" güncel porta göre yeniden yazar.',
    ),
  ).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Çözümleyicileri kur' })).toBeInTheDocument();
});

test('installing resolvers over a foreign file confirms first, listing every affected suffix, and does nothing when declined', async () => {
  const calls = mock(
    {
      dns_install_resolvers: () => ({
        ...view,
        tlds: [
          { tld: 'test', resolver: { state: 'ok' } },
          { tld: 'dev', resolver: { state: 'ok' } },
        ],
      }),
    },
    {
      ...view,
      tlds: [
        { tld: 'test', resolver: { state: 'foreign', content: '# from Herd\n' } },
        { tld: 'dev', resolver: { state: 'foreign', content: '# from Herd\n' } },
      ],
    },
  );
  render(
    <>
      <DnsPage />
      <ToastHost />
    </>,
  );
  const install = await screen.findByRole('button', { name: 'Çözümleyicileri kur' });
  const confirm = stubConfirm(false);
  await userEvent.click(install);
  expect(confirm).toHaveBeenCalledWith(
    "Başka bir aracın dosyası değiştirilsin mi? .test, .dev için çözümleyici dosyasını başka bir araç yazmış. Yerine StackPort'unki yazılır.",
  );
  expect(calls.some(([c]) => c === 'dns_install_resolvers')).toBe(false);

  confirm.mockReturnValue(true);
  await userEvent.click(install);
  await waitFor(() => expect(calls.some(([c]) => c === 'dns_install_resolvers')).toBe(true));
  expect(await screen.findByText('Çözümleyici dosyaları yazıldı')).toBeInTheDocument();
});

test('installing resolvers asks nothing when no row is foreign', async () => {
  const calls = mock({
    dns_install_resolvers: () => ({
      ...view,
      tlds: [
        { tld: 'test', resolver: { state: 'ok' } },
        { tld: 'localdev', resolver: { state: 'ok' } },
      ],
    }),
  });
  render(
    <>
      <DnsPage />
      <ToastHost />
    </>,
  );
  const install = await screen.findByRole('button', { name: 'Çözümleyicileri kur' });
  const confirm = stubConfirm(false);
  await userEvent.click(install);
  await waitFor(() => expect(calls.some(([c]) => c === 'dns_install_resolvers')).toBe(true));
  expect(confirm).not.toHaveBeenCalled();
});
