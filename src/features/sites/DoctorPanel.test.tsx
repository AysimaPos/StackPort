import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { type ComponentProps } from 'react';
import { ToastHost } from '../../components/Toast/ToastHost';
import { useJobsStore } from '../../stores/jobs';
import { useSitesStore } from '../../stores/sites';
import { useToasts } from '../../stores/toasts';
import type { DoctorReport } from '../../types';
import { DoctorPanel } from './DoctorPanel';
import {
  doctorCalls,
  envFinding,
  finding,
  mock,
  openDoctor,
  originalClipboard,
  reportOf,
  shop,
  view,
} from './DoctorPanel.fixtures';

beforeEach(() => {
  useSitesStore.setState({ view: null, loading: false, saving: false, reports: {} });
  useJobsStore.setState({ jobs: {}, order: [] });
  useToasts.setState({ toasts: [] });
});

afterEach(() => {
  Object.assign(navigator, { clipboard: originalClipboard });
});

function renderPanel(report: DoctorReport | null, over: Partial<ComponentProps<typeof DoctorPanel>> = {}) {
  const props = { onRun: vi.fn(), onFix: vi.fn(), onClose: vi.fn() };
  render(
    <>
      <DoctorPanel view={shop} report={report} busy={false} {...props} {...over} />
      <ToastHost />
    </>,
  );
  return props;
}

test('renders a row per finding with its severity badge text', () => {
  renderPanel(
    reportOf([
      finding({ check: 'appKey', severity: 'error', title: 'APP_KEY yok', detail: 'Anahtar üretilmeli' }),
      finding({ check: 'appUrl', severity: 'warn', title: 'APP_URL farklı', detail: 'Adres eşleşmiyor' }),
      finding({ check: 'laravelLog', severity: 'info', title: 'laravel.log büyük', detail: '12 MB' }),
    ]),
  );
  expect(screen.getByText('Hata')).toBeInTheDocument();
  expect(screen.getByText('Uyarı')).toBeInTheDocument();
  expect(screen.getByText('Bilgi')).toBeInTheDocument();
  expect(screen.getByText('APP_KEY yok')).toBeInTheDocument();
  expect(screen.getByText('Adres eşleşmiyor')).toBeInTheDocument();
  expect(screen.getByText('12 MB')).toBeInTheDocument();
  expect(screen.getAllByRole('listitem')).toHaveLength(3);
});

test('only fixable findings get a fix button', () => {
  renderPanel(
    reportOf([
      envFinding,
      finding({ check: 'certificate', severity: 'warn', title: 'Sertifika yok', detail: '' }),
    ]),
  );
  expect(screen.getAllByRole('button', { name: 'Düzelt' })).toHaveLength(1);
});

test('a finding with a command shows it, offers copy, and never offers a fix', async () => {
  Object.assign(navigator, { clipboard: { writeText: vi.fn() } });
  const command = 'sudo chown -R me:staff /projects/shop';
  renderPanel(
    reportOf([
      finding({
        check: 'permissions',
        severity: 'warn',
        title: 'storage ve bootstrap/cache başka bir kullanıcıya ait',
        detail: '3 dosya başka bir kullanıcıya ait',
        // Deliberately fixable: the command is what has to suppress the fix button.
        fixable: true,
        command,
      }),
    ]),
  );
  expect(screen.getByText(command)).toBeInTheDocument();
  expect(screen.getByText('Bu komutu kendi terminalinde çalıştır')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Düzelt' })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: /Kopyala/ }));
  expect(navigator.clipboard.writeText).toHaveBeenCalledWith(command);
  expect(await screen.findByText('Kopyalandı')).toBeInTheDocument();
});

test('an ok-only report renders the Site hazır row and no buttons', () => {
  renderPanel(
    reportOf([
      finding({
        check: 'overall',
        severity: 'ok',
        title: 'Site hazır',
        detail: 'Kontrollerde sorun görünmüyor.',
      }),
    ]),
  );
  expect(screen.getByText('Site hazır')).toBeInTheDocument();
  expect(screen.getByText('Tamam')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Düzelt' })).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: /Kopyala/ })).not.toBeInTheDocument();
});

test('opening a card runs the doctor once and the panel shows what it found', async () => {
  const calls = mock();
  await openDoctor();
  expect(await screen.findByText('.env yok')).toBeInTheDocument();
  expect(screen.getByRole('region', { name: 'Laravel doctor' })).toBeInTheDocument();
  await waitFor(() => expect(doctorCalls(calls)).toBe(1));
});

test('a doctor that fails shows the error in the panel and the run button retries it', async () => {
  let fail = true;
  const calls: Array<[string, unknown]> = [];
  mockIPC(
    (cmd, args) => {
      calls.push([cmd, args]);
      if (cmd === 'sites_list') return view;
      if (cmd === 'sites_doctor') {
        return fail
          ? Promise.reject({ kind: 'notFound', message: 'Site bulunamadı: shop' })
          : reportOf([envFinding]);
      }
      return undefined;
    },
    { shouldMockEvents: true },
  );
  await openDoctor();
  expect(await screen.findAllByText('Site bulunamadı: shop')).not.toHaveLength(0);
  fail = false;
  await userEvent.click(screen.getByRole('button', { name: 'Tekrar kontrol et' }));
  expect(await screen.findByText('.env yok')).toBeInTheDocument();
});

test('a clipboard that is not there is reported in Turkish', async () => {
  Object.assign(navigator, { clipboard: undefined });
  renderPanel(reportOf([finding({ check: 'permissions', command: 'sudo chown -R me /projects/shop' })]));
  await userEvent.click(screen.getByRole('button', { name: /Kopyala/ }));
  expect(await screen.findByText('Kopyalanamadı')).toBeInTheDocument();
});
