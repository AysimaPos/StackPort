import { mockIPC } from '@tauri-apps/api/mocks';
import { useSitesStore } from './sites';
import type { DoctorReport, Site, SiteForm, SitesView, SiteView } from '../types';

const site: Site = {
  id: 'shop',
  name: 'shop.test',
  domain: 'shop.test',
  aliases: [],
  path: '/Users/x/projects/shop',
  publicPath: 'public',
  kind: 'laravel',
  php: '8.4',
  ssl: true,
  forceHttps: true,
  maxBodySize: '256m',
  createdAt: '2026-09-17T22:36:57.437917+03:00',
};

const siteView: SiteView = {
  site,
  url: 'https://shop.test',
  httpUrl: 'http://shop.test',
  httpsUrl: 'https://shop.test',
  folderExists: true,
  phpInstalled: true,
  phpEffective: '8.4',
  certDaysLeft: 397,
  confPath: '/Applications/StackPort/config/nginx/sites/20-shop.conf',
  customDir: '/Applications/StackPort/config/nginx/sites/shop.custom',
  accessLogId: 'site:shop:access',
  errorLogId: 'site:shop:error',
  laravelLogId: 'site:shop:laravel',
};

const view: SitesView = {
  sites: [siteView],
  tlds: ['test'],
  phpSeries: ['8.4'],
  defaultPhp: '8.4',
  wwwDir: '/Applications/StackPort/www',
  nginxInstalled: true,
  nginxRunning: true,
  composerInstalled: true,
  mysqlRunning: true,
};

const report: DoctorReport = {
  siteId: 'shop',
  findings: [],
  checkedAt: '2026-09-17T22:36:57.658300+03:00',
};

const form: SiteForm = {
  name: 'shop',
  domain: 'shop.test',
  aliases: [],
  path: '/Users/x/projects/shop',
  publicPath: 'public',
  kind: 'laravel',
  php: '8.4',
  ssl: true,
  forceHttps: true,
  maxBodySize: '256m',
};

beforeEach(() => useSitesStore.setState({ view: null, loading: false, saving: false, reports: {} }));

test('load populates the view from sites_list', async () => {
  mockIPC((cmd) => (cmd === 'sites_list' ? view : undefined));
  await useSitesStore.getState().load();
  expect(useSitesStore.getState().view?.sites).toHaveLength(1);
});

test('add sends the form under a "form" key and keeps the report', async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'sites_add') return { site: siteView, report, nginxReloaded: true };
    if (cmd === 'sites_list') return view;
    return undefined;
  });

  await useSitesStore.getState().add(form);

  expect(calls[0]).toEqual(['sites_add', { form }]);
  expect(useSitesStore.getState().reports['shop']).toEqual(report);
  expect(calls.map((c) => c[0])).toEqual(['sites_add', 'sites_list']);
});

test('update sends both the id and the form', async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'sites_update') return { site: siteView, report, nginxReloaded: true };
    if (cmd === 'sites_list') return view;
    return undefined;
  });

  await useSitesStore.getState().update('shop', form);

  expect(calls[0]).toEqual(['sites_update', { id: 'shop', form }]);
});

test('remove replaces the view with what the command returns and forgets the report', async () => {
  useSitesStore.setState({ view, reports: { shop: report } });
  const emptyView: SitesView = { ...view, sites: [] };
  mockIPC((cmd) => (cmd === 'sites_remove' ? emptyView : undefined));

  await useSitesStore.getState().remove('shop');

  expect(useSitesStore.getState().view).toEqual(emptyView);
  expect(useSitesStore.getState().reports['shop']).toBeUndefined();
});

test('doctor, fix and envApply all store the report under its own siteId', async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'sites_doctor') return report;
    if (cmd === 'sites_doctor_fix') return { report, jobId: null, command: null };
    if (cmd === 'sites_env_apply') return report;
    if (cmd === 'sites_list') return view;
    return undefined;
  });

  await useSitesStore.getState().doctor('shop');
  expect(useSitesStore.getState().reports['shop']).toEqual(report);
  useSitesStore.setState({ reports: {} });

  await useSitesStore.getState().fix('shop', 'vendor');
  expect(calls).toContainEqual(['sites_doctor_fix', { id: 'shop', check: 'vendor' }]);
  expect(useSitesStore.getState().reports['shop']).toEqual(report);
  useSitesStore.setState({ reports: {} });

  await useSitesStore.getState().envApply('shop', [{ key: 'APP_URL', from: null, to: 'https://shop.test' }]);
  expect(useSitesStore.getState().reports['shop']).toEqual(report);
});

test('envPreview returns the rows without touching the view', async () => {
  useSitesStore.setState({ view });
  mockIPC((cmd) =>
    cmd === 'sites_env_preview'
      ? [{ key: 'APP_URL', from: 'http://localhost', to: 'https://shop.test' }]
      : undefined,
  );

  const rows = await useSitesStore.getState().envPreview('shop');

  expect(rows).toEqual([{ key: 'APP_URL', from: 'http://localhost', to: 'https://shop.test' }]);
  expect(useSitesStore.getState().view).toBe(view);
});

test('saving is true during a mutating call and false again after a rejection, leaving the view untouched', async () => {
  useSitesStore.setState({ view });
  let rejectAdd: (e: unknown) => void = () => undefined;
  mockIPC((cmd) =>
    cmd === 'sites_add'
      ? new Promise((_resolve, reject) => {
          rejectAdd = reject;
        })
      : undefined,
  );

  const pending = useSitesStore.getState().add(form);
  expect(useSitesStore.getState().saving).toBe(true);
  rejectAdd({ kind: 'invalidInput', message: 'Geçersiz alan adı' });
  await expect(pending).rejects.toMatchObject({ kind: 'invalidInput' });

  expect(useSitesStore.getState().saving).toBe(false);
  expect(useSitesStore.getState().view).toBe(view);
});

test('a refresh that fails after a successful command does not turn the success into a failure', async () => {
  useSitesStore.setState({ view, reports: {} });
  mockIPC((cmd) => {
    if (cmd === 'sites_add') return { site: siteView, report, nginxReloaded: true };
    if (cmd === 'sites_list') return Promise.reject({ kind: 'configInvalid', message: 'sites.json okunamadı' });
    return undefined;
  });

  // The site IS saved: the caller gets the result, the report is filed, and the stale list is
  // left for the page's own reload (driven by `sites:changed`) to replace or to report.
  const result = await useSitesStore.getState().add(form);
  expect(result.nginxReloaded).toBe(true);
  expect(useSitesStore.getState().reports[report.siteId]).toEqual(report);
  expect(useSitesStore.getState().view).toBe(view);
  expect(useSitesStore.getState().saving).toBe(false);
});

test('load rejects with the backend error and leaves view null', async () => {
  mockIPC((cmd) =>
    cmd === 'sites_list' ? Promise.reject({ kind: 'configInvalid', message: 'sites.json okunamadı' }) : undefined,
  );

  await expect(useSitesStore.getState().load()).rejects.toMatchObject({ kind: 'configInvalid' });
  expect(useSitesStore.getState().view).toBeNull();
});

test('pickFolder passes no arguments and returns null when the dialog is dismissed', async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    return null;
  });

  const result = await useSitesStore.getState().pickFolder();

  expect(calls).toEqual([['sites_pick_folder', {}]]);
  expect(result).toBeNull();
});
