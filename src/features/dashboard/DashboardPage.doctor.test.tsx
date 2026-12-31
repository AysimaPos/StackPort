import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useDoctorStore } from '../../stores/doctor';
import { usePackagesStore } from '../../stores/packages';
import { useServicesStore } from '../../stores/services';
import { useSettingsStore } from '../../stores/settings';
import { useSitesStore } from '../../stores/sites';
import { useToasts } from '../../stores/toasts';
import type { SystemDoctorReport } from '../../types';
import { mock, renderPage, sitesView } from './DashboardPage.fixtures';

beforeEach(() => {
  usePackagesStore.setState({ catalog: [], loading: false });
  useServicesStore.setState({ byId: {}, order: [], busy: {} });
  useSettingsStore.setState({ config: null });
  useSitesStore.setState({ view: null, loading: false, saving: false, reports: {} });
  useDoctorStore.setState({ report: null, loading: false, fixing: null });
  useToasts.setState({ toasts: [] });
});

// One error, one warning and one `ok` finding: the card summarises the two that are not `ok`.
const doctorReport: SystemDoctorReport = {
  findings: [
    {
      id: 'resolverMissing',
      key: 'test',
      severity: 'error',
      title: '.test alan adları çözülmüyor',
      detail: '/etc/resolver/test yok.',
      fix: 'installResolvers',
      needsAdmin: true,
      command: null,
      link: '/dns',
    },
    {
      id: 'diskLow',
      key: null,
      severity: 'warn',
      title: 'Disk alanı azalıyor',
      detail: '3 GB kaldı.',
      fix: null,
      needsAdmin: false,
      command: null,
      link: null,
    },
    {
      id: 'caUntrusted',
      key: null,
      severity: 'ok',
      title: 'CA güvenilir',
      detail: 'Anahtar zincirinde.',
      fix: null,
      needsAdmin: false,
      command: null,
      link: null,
    },
  ],
  counts: { ok: 1, info: 0, warn: 1, error: 1 },
  checkedAt: '2026-09-18T10:20:00+03:00',
};

// The doctor's checks shell out to `lsof`, `security`, `defaults`, `pgrep` and possibly Homebrew.
// A dashboard that ran them on every mount would spawn all of that behind the user's back, so the
// card shows the last report the session already has — and offers the run as a click.
test('the doctor card offers to run the checks when there is no report and never runs them by itself', async () => {
  const calls = mock({ sites_list: () => sitesView, doctor_run: () => doctorReport });
  renderPage();
  expect(await screen.findByText('Henüz kontrol yapılmadı.')).toBeInTheDocument();
  expect(calls.some(([c]) => c === 'doctor_run')).toBe(false);
  await userEvent.click(screen.getByRole('button', { name: 'Kontrol et' }));
  expect(await screen.findByText('1 hata, 1 uyarı, 0 bilgi')).toBeInTheDocument();
  expect(calls.filter(([c]) => c === 'doctor_run')).toHaveLength(1);
});

test('the doctor card summarises a cached report', async () => {
  useDoctorStore.setState({ report: doctorReport });
  mock({ sites_list: () => sitesView });
  renderPage();
  expect(await screen.findByText('1 hata, 1 uyarı, 0 bilgi')).toBeInTheDocument();
  // The first two findings that are not `ok`, each a link when the backend gave it one.
  expect(screen.getByRole('link', { name: '.test alan adları çözülmüyor' })).toHaveAttribute('href', '/dns');
  expect(screen.getByText('Disk alanı azalıyor')).toBeInTheDocument();
  expect(screen.queryByText('Her şey yolunda')).not.toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Kontrol et' })).not.toBeInTheDocument();
  const doctorLink = screen.getByRole('link', { name: "Doctor'a git" });
  expect(doctorLink).toHaveAttribute('href', '/doctor');
  expect(doctorLink.querySelector('button')).toBeNull();
});

// The same `finding.link` the Doctor page whitelists: a route this app does not own must not
// become a link that drops the user on an empty content area (the router has no `*` fallback).
test('the doctor card renders a finding whose link is not an in-app route as plain text', async () => {
  useDoctorStore.setState({
    report: {
      ...doctorReport,
      findings: [{ ...doctorReport.findings[0]!, link: 'https://evil.test' }],
      counts: { ok: 0, info: 0, warn: 0, error: 1 },
    },
  });
  mock({ sites_list: () => sitesView });
  renderPage();
  expect(await screen.findByText('.test alan adları çözülmüyor')).toBeInTheDocument();
  expect(screen.queryByRole('link', { name: '.test alan adları çözülmüyor' })).not.toBeInTheDocument();
});

// The report is cached across visits on purpose, so a three-day-old one reads as current unless
// the card says when it was taken.
test('the doctor card says when the cached report was taken', async () => {
  useDoctorStore.setState({ report: doctorReport });
  mock({ sites_list: () => sitesView });
  renderPage();
  expect(await screen.findByText(/^18 Eylül 2026 \d\d:20 itibarıyla$/)).toBeInTheDocument();
});

test('the doctor card says everything is fine when a report has nothing to report', async () => {
  useDoctorStore.setState({
    report: {
      ...doctorReport,
      findings: [doctorReport.findings[2]!],
      counts: { ok: 1, info: 0, warn: 0, error: 0 },
    },
  });
  mock({ sites_list: () => sitesView });
  renderPage();
  expect(await screen.findByText('Her şey yolunda')).toBeInTheDocument();
  expect(screen.getByText('0 hata, 0 uyarı, 0 bilgi')).toBeInTheDocument();
});
