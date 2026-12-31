import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { useLogsStore } from '../../stores/logs';
import { useSitesStore } from '../../stores/sites';
import { useToasts } from '../../stores/toasts';
import type { DoctorReport, EnvChange, SiteCheck, SiteView } from '../../types';
import { mock, renderPage, shop, view } from './SitesPage.fixtures';

beforeEach(() => {
  useSitesStore.setState({ view: null, loading: false, saving: false, reports: {} });
  useLogsStore.setState({ sources: [], selectedId: null, text: '', nextOffset: null, truncated: false });
  useToasts.setState({ toasts: [] });
});

test('the Doctor button toggles openDoctorId for that card', async () => {
  mock();
  renderPage();
  const doctor = (await screen.findAllByRole('button', { name: 'Doctor' }))[0]!;
  expect(doctor).toHaveAttribute('aria-expanded', 'false');
  await userEvent.click(doctor);
  expect(doctor).toHaveAttribute('aria-expanded', 'true');
  await userEvent.click(doctor);
  expect(doctor).toHaveAttribute('aria-expanded', 'false');
});

/** A report for whichever site the page asked about, carrying `check` as its only finding. */
const reportWith = (args: unknown, check: SiteCheck, title: string): DoctorReport => ({
  siteId: (args as { id: string }).id,
  findings: [{ check, severity: 'error', title, detail: '', fixable: check === 'env', command: null }],
  checkedAt: '2026-09-17T12:40:00+03:00',
});

test('the helper is not rendered for a site whose report still has an env finding', async () => {
  mock({ sites_doctor: (args) => reportWith(args, 'env', '.env yok') });
  renderPage();
  await userEvent.click((await screen.findAllByRole('button', { name: 'Doctor' }))[0]!);
  expect(await screen.findByText('.env yok')).toBeInTheDocument();
  expect(screen.queryByText('.env yardımcısı')).not.toBeInTheDocument();
});

test('an unreadable .env keeps the helper away too', async () => {
  mock({ sites_doctor: (args) => reportWith(args, 'envUnreadable', '.env okunamıyor') });
  renderPage();
  await userEvent.click((await screen.findAllByRole('button', { name: 'Doctor' }))[0]!);
  expect(await screen.findByText('.env okunamıyor')).toBeInTheDocument();
  expect(screen.queryByText('.env yardımcısı')).not.toBeInTheDocument();
});

test('a static site gets the doctor panel but no .env helper', async () => {
  mock({ sites_doctor: (args) => reportWith(args, 'certificate', 'Sertifika yok') });
  renderPage();
  await userEvent.click((await screen.findAllByRole('button', { name: 'Doctor' }))[1]!);
  expect(await screen.findByText('Sertifika yok')).toBeInTheDocument();
  expect(screen.queryByText('.env yardımcısı')).not.toBeInTheDocument();
});

test("opening a card's doctor never shows what the previous card left behind", async () => {
  mockIPC(
    (cmd, args) => {
      if (cmd === 'sites_list') return view;
      if (cmd === 'sites_env_preview') return [];
      if (cmd === 'sites_doctor') {
        // The static site's pass fails; the Laravel one's succeeds and is remembered.
        return (args as { id: string }).id === 'docs'
          ? Promise.reject({ kind: 'notFound', message: 'Site bulunamadı: docs' })
          : {
              siteId: 'shop',
              findings: [
                {
                  check: 'certificate',
                  severity: 'warn',
                  title: 'Sertifika yok',
                  detail: '',
                  fixable: false,
                  command: null,
                },
              ],
              checkedAt: '2026-09-17T12:40:00+03:00',
            };
      }
      return undefined;
    },
    { shouldMockEvents: true },
  );
  renderPage();
  const doctors = await screen.findAllByRole('button', { name: 'Doctor' });
  await userEvent.click(doctors[0]!);
  expect(await screen.findByText('Sertifika yok')).toBeInTheDocument();
  await userEvent.click(doctors[0]!);
  await userEvent.click(doctors[1]!);
  expect(await screen.findAllByText('Site bulunamadı: docs')).not.toHaveLength(0);
  await userEvent.click(doctors[1]!);
  await userEvent.click(doctors[0]!);
  // The report is remembered, so no second pass runs — and the failure of the other card must
  // not be sitting in this panel. (The toast for it may still be on screen; the panel may not.)
  const panel = within(await screen.findByRole('region', { name: 'Laravel doctor' }));
  expect(panel.getByText('Sertifika yok')).toBeInTheDocument();
  expect(panel.queryByText('Site bulunamadı: docs')).not.toBeInTheDocument();
});

/** A second Laravel site, so a `.env` preview can be raced between two cards. */
const blog: SiteView = {
  ...shop,
  site: { ...shop.site, id: 'blog', name: 'Blog', domain: 'blog.test', aliases: [] },
  url: 'https://blog.test',
  httpUrl: 'http://blog.test',
  httpsUrl: 'https://blog.test',
  accessLogId: 'site:blog:access',
  errorLogId: 'site:blog:error',
  laravelLogId: 'site:blog:laravel',
};

const cleanReport = (args: unknown): DoctorReport => ({
  siteId: (args as { id: string }).id,
  findings: [
    { check: 'overall', severity: 'ok', title: 'Site hazır', detail: '', fixable: false, command: null },
  ],
  checkedAt: '2026-09-17T12:40:00+03:00',
});

test('the Doctor button points at the panel it opens', async () => {
  mock({ sites_doctor: (args) => reportWith(args, 'certificate', 'Sertifika yok') });
  renderPage();
  const doctor = (await screen.findAllByRole('button', { name: 'Doctor' }))[0]!;
  expect(doctor).not.toHaveAttribute('aria-controls');
  await userEvent.click(doctor);
  const panel = await screen.findByRole('region', { name: 'Laravel doctor' });
  expect(panel).toHaveAttribute('id', 'site-doctor-shop');
  expect(doctor).toHaveAttribute('aria-controls', 'site-doctor-shop');
});

test('a doctor answer that lands after the open card changed is dropped', async () => {
  let failShop: (e: unknown) => void = () => undefined;
  mockIPC(
    (cmd, args) => {
      if (cmd === 'sites_list') return view;
      if (cmd === 'sites_env_preview') return [];
      if (cmd === 'sites_doctor') {
        return (args as { id: string }).id === 'shop'
          ? new Promise((_resolve, reject) => {
              failShop = reject;
            })
          : reportWith(args, 'certificate', 'Sertifika yok');
      }
      return undefined;
    },
    { shouldMockEvents: true },
  );
  renderPage();
  const doctors = await screen.findAllByRole('button', { name: 'Doctor' });
  await userEvent.click(doctors[0]!);
  await userEvent.click(doctors[0]!);
  await userEvent.click(doctors[1]!);
  expect(await screen.findByText('Sertifika yok')).toBeInTheDocument();
  failShop({ kind: 'internal', message: 'Shop doctoru patladı' });
  // The toast proves the rejection was processed; the panel belongs to the other card now.
  expect(await screen.findAllByText('Shop doctoru patladı')).not.toHaveLength(0);
  const panel = within(screen.getByRole('region', { name: 'Laravel doctor' }));
  expect(panel.queryByText('Shop doctoru patladı')).not.toBeInTheDocument();
  expect(panel.getByText('Sertifika yok')).toBeInTheDocument();
});

test('preview rows that land after the open card changed never reach the new card', async () => {
  let sendShopRows: (rows: EnvChange[]) => void = () => undefined;
  const calls: Array<[string, unknown]> = [];
  mockIPC(
    (cmd, args) => {
      calls.push([cmd, args]);
      if (cmd === 'sites_list') return { ...view, sites: [shop, blog] };
      if (cmd === 'sites_doctor') return cleanReport(args);
      if (cmd === 'sites_env_preview') {
        return (args as { id: string }).id === 'shop'
          ? new Promise<EnvChange[]>((resolve) => {
              sendShopRows = resolve;
            })
          : [{ key: 'APP_URL', from: null, to: 'https://blog.test' }];
      }
      return undefined;
    },
    { shouldMockEvents: true },
  );
  renderPage();
  const doctors = await screen.findAllByRole('button', { name: 'Doctor' });
  await userEvent.click(doctors[0]!);
  await screen.findByText('.env yardımcısı');
  await userEvent.click(doctors[0]!);
  await userEvent.click(doctors[1]!);
  expect(await screen.findByText('APP_URL')).toBeInTheDocument();
  sendShopRows([{ key: 'DB_DATABASE', from: null, to: 'shop' }]);
  await waitFor(() => expect(screen.getByText('APP_URL')).toBeInTheDocument());
  expect(screen.queryByText('DB_DATABASE')).not.toBeInTheDocument();
  // And applying here can only ever post this card's own rows.
  await userEvent.click(screen.getByRole('button', { name: 'Değişiklikleri uygula' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'sites_env_apply')).toBe(true));
  expect(calls.find(([c]) => c === 'sites_env_apply')?.[1]).toEqual({
    id: 'blog',
    changes: [{ key: 'APP_URL', from: null, to: 'https://blog.test' }],
  });
});
