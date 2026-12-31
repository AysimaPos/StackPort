import { render } from '@testing-library/react';
import { mockIPC } from '@tauri-apps/api/mocks';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router';
import { ToastHost } from '../../components/Toast/ToastHost';
import { makeSite, makeSitesView, makeSiteView } from '../../test/siteFixtures';
import type { SitesView, SiteView } from '../../types';
import { SitesPage } from './SitesPage';

export const shop: SiteView = makeSiteView();

export const docs: SiteView = makeSiteView({
  site: makeSite({
    id: 'docs',
    name: 'Docs',
    domain: 'docs.test',
    aliases: [],
    path: '/projects/docs',
    publicPath: '',
    kind: 'static',
    php: null,
    ssl: false,
    forceHttps: false,
    maxBodySize: '64m',
    createdAt: '2026-09-17T09:30:00Z',
  }),
  url: 'http://docs.test',
  httpUrl: 'http://docs.test',
  httpsUrl: null,
  phpEffective: null,
  certDaysLeft: null,
  confPath: '/Applications/StackPort/config/nginx/sites/20-docs.conf',
  customDir: '/Applications/StackPort/config/nginx/sites/docs.custom',
  accessLogId: 'site:docs:access',
  errorLogId: 'site:docs:error',
  laravelLogId: null,
});

export const view: SitesView = makeSitesView({ sites: [shop, docs] });

export function Probe() {
  const here = useLocation();
  return (
    <>
      <p data-testid="location">{here.pathname}</p>
      <p data-testid="search">{here.search}</p>
    </>
  );
}

export function renderPage(entry = '/sites') {
  return render(
    <MemoryRouter initialEntries={[entry]}>
      <SitesPage />
      <ToastHost />
      <Routes>
        <Route path="*" element={<Probe />} />
      </Routes>
    </MemoryRouter>,
  );
}

export type Handler = (args: unknown) => unknown;

export function mock(handlers: Record<string, Handler> = {}, current: SitesView = view) {
  const calls: Array<[string, unknown]> = [];
  mockIPC(
    (cmd, args) => {
      calls.push([cmd, args]);
      if (cmd === 'sites_list') return current;
      // A clean-enough report makes the page offer the `.env` helper, which previews at once.
      if (cmd === 'sites_env_preview') return [];
      if (cmd === 'logs_sources') return [];
      if (cmd === 'logs_read') return { text: '', nextOffset: 0, size: 0, truncated: false };
      return handlers[cmd]?.(args);
    },
    { shouldMockEvents: true },
  );
  return calls;
}

export /** A list that loaded once and then went stale: `sites.json` stopped being readable. */
function mockGoingStale() {
  const state = { fail: false };
  const calls: Array<[string, unknown]> = [];
  mockIPC(
    (cmd, args) => {
      calls.push([cmd, args]);
      if (cmd === 'sites_list') {
        return state.fail
          ? Promise.reject({ kind: 'configInvalid', message: 'sites.json okunamadı', hint: STALE_HINT })
          : view;
      }
      return undefined;
    },
    { shouldMockEvents: true },
  );
  return { calls, state };
}

export const STALE_HINT = 'config/sites.json 2. satırdaki domain alanını düzelt.';
