import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router';
import { ToastHost } from '../../components/Toast/ToastHost';
import { useDoctorStore } from '../../stores/doctor';
import { useToasts } from '../../stores/toasts';
import type { CheckId, Severity, SystemDoctorFinding, SystemDoctorReport } from '../../types';
import { DoctorPage } from './DoctorPage';

/** A finding with every optional at its wire default (`null`, never a missing key). */
function finding(
  id: CheckId,
  severity: Severity,
  title: string,
  over: Partial<SystemDoctorFinding> = {},
): SystemDoctorFinding {
  return {
    id,
    key: null,
    severity,
    title,
    detail: `${title} — ayrıntı`,
    fix: null,
    needsAdmin: false,
    command: null,
    link: null,
    ...over,
  };
}

function report(findings: SystemDoctorFinding[]): SystemDoctorReport {
  const counts = { ok: 0, info: 0, warn: 0, error: 0 };
  for (const f of findings) counts[f.severity] += 1;
  return { findings, counts, checkedAt: '2026-09-18T10:20:00+03:00' };
}

const healthy = report([finding('allGood', 'ok', 'Her şey yolunda')]);

const resolver = finding('resolverMissing', 'error', '.test alan adları çözülmüyor', {
  key: 'test',
  fix: 'installResolvers',
  needsAdmin: true,
  link: '/dns',
});
const cert = finding('certificateExpiring', 'warn', 'shop.test sertifikası bitiyor', { link: '/ssl' });
const disk = finding('diskLow', 'info', 'Disk alanı azalıyor');

const orphan = (pid: string, title: string) =>
  finding('orphanProcess', 'warn', title, {
    key: pid,
    fix: 'stopProcess',
    detail: `pid ${pid} — services/php/8.4/sbin/php-fpm hâlâ çalışıyor`,
  });

type Handler = (args: unknown) => unknown;
function mock(handlers: Record<string, Handler> = {}) {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    return handlers[cmd]?.(args);
  });
  return calls;
}

function Probe() {
  return <p data-testid="location">{useLocation().pathname}</p>;
}

function renderPage() {
  return render(
    <MemoryRouter initialEntries={['/doctor']}>
      <DoctorPage />
      <ToastHost />
      <Routes>
        <Route path="*" element={<Probe />} />
      </Routes>
    </MemoryRouter>,
  );
}

/** The findings list, so a query never picks up the page header or a toast. */
const list = () => within(screen.getByRole('list', { name: 'Sistem Doctor' }));

const originalClipboard = navigator.clipboard;

beforeEach(() => {
  useDoctorStore.setState({ report: null, loading: false, fixing: null });
  useToasts.setState({ toasts: [] });
});

// One test replaces `navigator.clipboard` with a stub; put the original back so its call history
// cannot reach the next clipboard test somebody adds to this file.
afterEach(() => {
  Object.assign(navigator, { clipboard: originalClipboard });
});

test('offers to run the checks before it has a report', async () => {
  const calls = mock({ doctor_run: () => healthy });
  renderPage();
  expect(screen.getByText('Henüz kontrol yapılmadı')).toBeInTheDocument();
  // The page description belongs to the header; the empty state must not repeat it verbatim.
  expect(screen.getAllByText("StackPort'un çalışması için gereken her şeyi kontrol eder.")).toHaveLength(1);
  // The checks shell out to lsof, security, defaults, pgrep and Homebrew: nothing but a click
  // may start them.
  expect(calls.some(([c]) => c === 'doctor_run')).toBe(false);
  await userEvent.click(screen.getByRole('button', { name: 'Kontrol et' }));
  expect(await screen.findByText('Her şey yolunda')).toBeInTheDocument();
  expect(calls.filter(([c]) => c === 'doctor_run')).toHaveLength(1);
});

test('renders the findings the backend returned, in order, with their severity words', async () => {
  mock({ doctor_run: () => report([resolver, cert, disk]) });
  renderPage();
  await userEvent.click(screen.getByRole('button', { name: 'Kontrol et' }));
  await screen.findByText('.test alan adları çözülmüyor');
  expect(screen.getByText('1 hata, 1 uyarı, 1 bilgi')).toBeInTheDocument();
  const rows = list().getAllByRole('listitem');
  expect(rows.map((li) => li.textContent)).toEqual([
    expect.stringContaining('.test alan adları çözülmüyor'),
    expect.stringContaining('shop.test sertifikası bitiyor'),
    expect.stringContaining('Disk alanı azalıyor'),
  ]);
  expect(within(rows[0]!).getByText('Hata')).toBeInTheDocument();
  expect(within(rows[1]!).getByText('Uyarı')).toBeInTheDocument();
  expect(within(rows[2]!).getByText('Bilgi')).toBeInTheDocument();
});

test('a fixable finding offers Düzelt and sends its fix id and key', async () => {
  const calls = mock({ doctor_run: () => report([resolver]), doctor_fix: () => healthy });
  renderPage();
  await userEvent.click(screen.getByRole('button', { name: 'Kontrol et' }));
  await screen.findByText('.test alan adları çözülmüyor');
  // The password dialog is announced before the click, not after it.
  expect(screen.getByText('Şifre sorulacak')).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Düzelt' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'doctor_fix')).toBe(true));
  expect(calls.filter(([c]) => c === 'doctor_fix')).toEqual([
    ['doctor_fix', { fix: 'installResolvers', key: 'test' }],
  ]);
  // `doctor_fix` answers a fresh report: the page just re-renders it.
  expect(await screen.findByText('Her şey yolunda')).toBeInTheDocument();
});

test('a finding with a command shows it verbatim and never offers a fix button', async () => {
  Object.assign(navigator, { clipboard: { writeText: vi.fn() } });
  const command = 'sudo launchctl bootout system /Library/LaunchDaemons/com.flyenv.helper.plist';
  mock({
    doctor_run: () => report([finding('leftover', 'info', 'FlyEnv kalıntısı', { command, key: 'flyenv' })]),
  });
  renderPage();
  await userEvent.click(screen.getByRole('button', { name: 'Kontrol et' }));
  expect(await screen.findByText(command)).toBeInTheDocument();
  expect(screen.getByText('StackPort başka araçların dosyalarını silmez.')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Düzelt' })).not.toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: /Kopyala/ }));
  expect(navigator.clipboard.writeText).toHaveBeenCalledWith(command);
  expect(await screen.findByText('Kopyalandı')).toBeInTheDocument();
});

test('a finding with no fix but a link offers doctor.open and navigates to that route', async () => {
  mock({ doctor_run: () => report([cert, disk]) });
  renderPage();
  await userEvent.click(screen.getByRole('button', { name: 'Kontrol et' }));
  const rows = await waitFor(() => list().getAllByRole('listitem'));
  expect(within(rows[0]!).queryByRole('button', { name: 'Düzelt' })).not.toBeInTheDocument();
  // `diskLow` leads nowhere, so it gets no link either.
  expect(within(rows[1]!).queryByRole('button', { name: 'Git' })).not.toBeInTheDocument();
  await userEvent.click(within(rows[0]!).getByRole('button', { name: 'Git' }));
  expect(screen.getByTestId('location')).toHaveTextContent('/ssl');
});

test('a link the app does not own is not rendered at all', async () => {
  mock({ doctor_run: () => report([finding('diskLow', 'info', 'Disk', { link: 'https://evil.test' })]) });
  renderPage();
  await userEvent.click(screen.getByRole('button', { name: 'Kontrol et' }));
  await screen.findByText('Disk');
  expect(screen.queryByRole('button', { name: 'Git' })).not.toBeInTheDocument();
});

test('a failed run shows the error state and keeps the retry button', async () => {
  let fail = true;
  const calls = mock({
    doctor_run: () =>
      fail ? Promise.reject({ kind: 'internal', message: 'Kontrol tamamlanamadı' }) : healthy,
  });
  renderPage();
  await userEvent.click(screen.getByRole('button', { name: 'Kontrol et' }));
  expect(await screen.findByText('Kontrol tamamlanamadı')).toBeInTheDocument();
  fail = false;
  await userEvent.click(screen.getByRole('button', { name: 'Tekrar dene' }));
  expect(await screen.findByText('Her şey yolunda')).toBeInTheDocument();
  expect(screen.queryByText('Kontrol tamamlanamadı')).not.toBeInTheDocument();
  expect(calls.filter(([c]) => c === 'doctor_run')).toHaveLength(2);
});

test('while one fix runs, the other fix buttons are disabled', async () => {
  const two = report([orphan('501', 'Eski php-fpm süreci'), orphan('502', 'Eski nginx süreci')]);
  mock({ doctor_run: () => two, doctor_fix: () => new Promise(() => undefined) });
  renderPage();
  await userEvent.click(screen.getByRole('button', { name: 'Kontrol et' }));
  const rows = await waitFor(() => list().getAllByRole('listitem'));
  await userEvent.click(within(rows[0]!).getByRole('button', { name: 'Düzelt' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Süreci durdur' }));
  // Two orphans share `stopProcess` and differ only by their pid, so the running row is found by
  // the pair, never by the fix id alone.
  expect(await within(rows[0]!).findByRole('button', { name: 'Düzeltiliyor…' })).toBeDisabled();
  expect(within(rows[1]!).getByRole('button', { name: 'Düzelt' })).toBeDisabled();
});

test('a process that moved on reports the conflict and re-runs the checks', async () => {
  const calls = mock({
    doctor_run: () => report([orphan('501', 'Eski php-fpm süreci')]),
    doctor_fix: () =>
      Promise.reject({ kind: 'conflict', message: 'Süreç artık bu durumda değil; yeniden tara' }),
  });
  renderPage();
  await userEvent.click(screen.getByRole('button', { name: 'Kontrol et' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Düzelt' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Süreci durdur' }));
  expect(await screen.findByText('Süreç artık bu durumda değil; yeniden tara')).toBeInTheDocument();
  await waitFor(() => expect(calls.filter(([c]) => c === 'doctor_run')).toHaveLength(2));
});

test('a declined password dialog is a warn toast and leaves the report standing', async () => {
  mock({
    doctor_run: () => report([resolver]),
    doctor_fix: () => Promise.reject({ kind: 'adminCancelled', message: 'Yönetici izni verilmedi' }),
  });
  renderPage();
  await userEvent.click(screen.getByRole('button', { name: 'Kontrol et' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Düzelt' }));
  await waitFor(() => expect(useToasts.getState().toasts).toHaveLength(1));
  expect(useToasts.getState().toasts[0]).toMatchObject({ tone: 'warn', title: 'Yönetici izni verilmedi' });
  expect(screen.getByText('.test alan adları çözülmüyor')).toBeInTheDocument();
});

// SIGTERM to a live pid is the one repair the doctor cannot undo by running again, so it is the
// one that asks first — and the question has to name the process it is about to end.
test('stopping a process asks first and sends nothing until it is confirmed', async () => {
  const calls = mock({
    doctor_run: () => report([orphan('501', 'Eski php-fpm süreci')]),
    doctor_fix: () => healthy,
  });
  renderPage();
  await userEvent.click(screen.getByRole('button', { name: 'Kontrol et' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Düzelt' }));
  const dialog = await screen.findByRole('dialog');
  expect(within(dialog).getByText(/pid 501/)).toBeInTheDocument();
  expect(within(dialog).getByText('Eski php-fpm süreci')).toBeInTheDocument();
  expect(calls.some(([c]) => c === 'doctor_fix')).toBe(false);

  await userEvent.click(within(dialog).getByRole('button', { name: 'İptal' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  expect(calls.some(([c]) => c === 'doctor_fix')).toBe(false);

  await userEvent.click(screen.getByRole('button', { name: 'Düzelt' }));
  await userEvent.click(await screen.findByRole('button', { name: 'Süreci durdur' }));
  await waitFor(() =>
    expect(calls.filter(([c]) => c === 'doctor_fix')).toEqual([
      ['doctor_fix', { fix: 'stopProcess', key: '501' }],
    ]),
  );
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
});

test('a fix that lands clears the banner a failed re-scan left behind', async () => {
  let failRun = false;
  mock({
    doctor_run: () =>
      failRun ? Promise.reject({ kind: 'internal', message: 'Kontrol tamamlanamadı' }) : report([resolver]),
    doctor_fix: () => healthy,
  });
  renderPage();
  await userEvent.click(screen.getByRole('button', { name: 'Kontrol et' }));
  await screen.findByText('.test alan adları çözülmüyor');
  failRun = true;
  await userEvent.click(screen.getByRole('button', { name: 'Kontrol et' }));
  expect(await screen.findByText('Kontrol tamamlanamadı')).toBeInTheDocument();
  // The fix answers a fresh report, so the banner claiming the page could not load is stale.
  await userEvent.click(screen.getByRole('button', { name: 'Düzelt' }));
  expect(await screen.findByText('Her şey yolunda')).toBeInTheDocument();
  expect(screen.queryByText('Kontrol tamamlanamadı')).not.toBeInTheDocument();
});
