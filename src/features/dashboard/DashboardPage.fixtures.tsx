import { render } from '@testing-library/react';
import { mockIPC } from '@tauri-apps/api/mocks';
import { MemoryRouter } from 'react-router';
import type { SiteView, SitesView, SystemInfo } from '../../types';
import { DashboardPage } from './DashboardPage';

export const system: SystemInfo = {
  osVersion: '27.3.1',
  arch: 'aarch64',
  cltInstalled: true,
  diskFreeBytes: 100_000_000_000,
  rootPath: '/Applications/StackPort',
  appVersion: '0.1.0',
};

export const shop: SiteView = {
  site: {
    id: 'shop',
    name: 'Shop',
    domain: 'shop.test',
    aliases: [],
    path: '/Users/x/projects/shop',
    publicPath: 'public',
    kind: 'laravel',
    php: '8.4',
    ssl: true,
    forceHttps: true,
    maxBodySize: '256m',
    createdAt: '2026-09-17T09:00:00Z',
  },
  url: 'https://shop.test',
  httpUrl: 'http://shop.test',
  httpsUrl: 'https://shop.test',
  folderExists: true,
  phpInstalled: true,
  phpEffective: '8.4',
  certDaysLeft: 380,
  confPath: '/Applications/StackPort/config/nginx/sites/20-shop.conf',
  customDir: '/Applications/StackPort/config/nginx/sites/shop.custom',
  accessLogId: 'site:shop:access',
  errorLogId: 'site:shop:error',
  laravelLogId: 'site:shop:laravel',
};

// A second site whose project folder was moved or deleted after it was added — the URL button
// must go inert rather than open a dead address.
export const gone: SiteView = {
  ...shop,
  site: { ...shop.site, id: 'gone', name: 'Gone', domain: 'gone.test' },
  url: 'https://gone.test',
  httpUrl: 'http://gone.test',
  httpsUrl: null,
  folderExists: false,
};

export const sitesView: SitesView = {
  sites: [shop, gone],
  tlds: ['test'],
  phpSeries: ['8.4'],
  defaultPhp: '8.4',
  wwwDir: '/Applications/StackPort/www',
  nginxInstalled: true,
  nginxRunning: true,
  composerInstalled: true,
  mysqlRunning: true,
};

export type Handler = (args: unknown) => unknown;

export /** The handful of commands `DashboardPage` fires on mount, plus whatever the test overrides. */
function mock(handlers: Record<string, Handler> = {}) {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    // A test's own handler wins over the mount defaults, so one can say "nginx is running" or
    // "phpMyAdmin is installed" without rebuilding the whole reply table.
    if (cmd in handlers) return handlers[cmd]?.(args);
    if (cmd === 'system_info') return system;
    if (cmd === 'packages_catalog') return [];
    if (cmd === 'services_list') return [];
    return undefined;
  });
  return calls;
}

export function renderPage() {
  return render(
    <MemoryRouter>
      <DashboardPage />
    </MemoryRouter>,
  );
}
