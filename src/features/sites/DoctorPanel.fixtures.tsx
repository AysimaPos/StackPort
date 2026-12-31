import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { useEffect } from 'react';
import { MemoryRouter } from 'react-router';
import { ToastHost } from '../../components/Toast/ToastHost';
import { onJobUpdate } from '../../lib/events';
import { useJobsStore } from '../../stores/jobs';
import { makeFinding, makeReport, makeSite, makeSitesView, makeSiteView } from '../../test/siteFixtures';
import type { DoctorReport, Finding, SitesView, SiteView } from '../../types';
import { SitesPage } from './SitesPage';

export const shop: SiteView = makeSiteView({
  site: makeSite({ aliases: [], forceHttps: false }),
  confPath: '/root/config/nginx/sites/20-shop.conf',
  customDir: '/root/config/nginx/sites/shop.custom',
});

export const view: SitesView = makeSitesView({
  sites: [shop],
  phpSeries: ['8.4'],
  wwwDir: '/root/www',
});

export const finding = makeFinding;

export const reportOf = (findings: Finding[]): DoctorReport => makeReport({ findings });

export /** The `.env` finding is the doctor's own fixable one, so it is what the fix flow is driven with. */
const envFinding = finding({
  check: 'env',
  severity: 'error',
  title: '.env yok',
  detail: '.env.example kopyalanabilir',
  fixable: true,
});

export /** `job:update` is subscribed once, app-wide, in `App`; the page only waits on the store. */
function JobEvents() {
  useEffect(() => {
    const un = onJobUpdate(useJobsStore.getState().applyUpdate);
    return () => void un.then((f) => f());
  }, []);
  return null;
}

export type Handler = (args: unknown) => unknown;

export function mock(handlers: Record<string, Handler> = {}, report: DoctorReport = reportOf([envFinding])) {
  const calls: Array<[string, unknown]> = [];
  mockIPC(
    (cmd, args) => {
      calls.push([cmd, args]);
      if (cmd === 'sites_list') return view;
      if (cmd === 'sites_doctor') return report;
      // A fix that clears the `.env` finding makes the page offer the helper, which previews.
      if (cmd === 'sites_env_preview') return [];
      return handlers[cmd]?.(args);
    },
    { shouldMockEvents: true },
  );
  return calls;
}

export const doctorCalls = (calls: Array<[string, unknown]>) =>
  calls.filter(([c]) => c === 'sites_doctor').length;

export async function openDoctor() {
  render(
    <MemoryRouter initialEntries={['/sites']}>
      <JobEvents />
      <SitesPage />
      <ToastHost />
    </MemoryRouter>,
  );
  await userEvent.click(await screen.findByRole('button', { name: 'Doctor' }));
}

export const originalClipboard = navigator.clipboard;
