import type { ServiceState, ServiceStatus, SiteView } from '../../types';
import { shop } from './DashboardPage.fixtures';
import { routeOf, type RouteInput } from './route';

const service = (id: string, name: string, state: ServiceState = 'running', version: string | null = null) =>
  ({ id, name, state, version }) as ServiceStatus;

const running = [
  service('dns', 'DNS'),
  service('mysql-8.4', 'MySQL 8.4.13', 'running', '8.4.13'),
  service('nginx', 'Nginx 1.30.9', 'running', '1.30.9'),
  service('php-8.3', 'PHP-FPM 8.3', 'stopped', '8.3.37'),
  service('php-8.4', 'PHP-FPM 8.4', 'running', '8.4.24'),
];
const ports = { http: 80, https: 443, mysql: 3306, dns: 35353 };
const route = (over: Partial<RouteInput> = {}) =>
  routeOf({ site: shop, services: running, ports, tlds: ['test'], defaultPhp: '8.4', ...over });
const withState = (id: string, state: ServiceState) =>
  running.map((s) => (s.id === id ? { ...s, state } : s));
const site = (over: Partial<SiteView['site']>, view: Partial<SiteView> = {}): SiteView => ({
  ...shop,
  ...view,
  site: { ...shop.site, ...over },
});

test('a request passes every stop when all of them run', () => {
  const r = route();
  expect(r.address).toBe('shop.test');
  expect(r.stops.map((s) => s.kind)).toEqual(['browser', 'dns', 'nginx', 'php', 'mysql']);
  expect(r.stops.map((s) => s.detail)).toEqual([null, '*.test', 'HTTPS 443', '8.4.24', '3306']);
  expect(r.reach).toBe(4);
  expect(r.problem).toBeNull();
  expect(r.moving).toBe(false);
});

test('the line ends before the first stop that does not answer', () => {
  const r = route({ services: withState('nginx', 'stopped') });
  expect(r.reach).toBe(1);
  expect(r.problem).toEqual({ at: 'nginx', reason: 'stopped', name: 'Nginx' });
});

test('a crash is named before a service that is merely switched off', () => {
  const services = withState('dns', 'stopped').map((s) =>
    s.id === 'php-8.4' ? { ...s, state: 'failed' as const } : s,
  );
  const r = route({ services });
  expect(r.reach).toBe(0);
  expect(r.problem).toEqual({ at: 'php', reason: 'failed', name: 'PHP 8.4' });
});

test('the PHP stop is the series of the site, not whichever series happens to run', () => {
  const r = route({ site: site({ php: '8.3' }, { phpEffective: '8.3' }) });
  expect(r.stops[3]).toMatchObject({ name: 'PHP 8.3', state: 'stopped' });
  expect(r.problem).toEqual({ at: 'php', reason: 'stopped', name: 'PHP 8.3' });
});

test('a series that is not installed is a missing stop, named after what the site asks for', () => {
  const r = route({ site: site({ php: '8.1' }, { phpEffective: '8.1', phpInstalled: false }) });
  expect(r.stops[3]).toMatchObject({ name: 'PHP 8.1', state: 'missing', detail: null });
  expect(r.problem).toEqual({ at: 'php', reason: 'missing', name: 'PHP 8.1' });
});

test('a static site needs neither PHP nor MySQL, so a stopped MySQL is not its problem', () => {
  const r = route({
    site: site({ kind: 'static', php: null, ssl: false }, { httpsUrl: null, phpEffective: null }),
    services: withState('mysql-8.4', 'stopped'),
  });
  expect(r.stops.map((s) => s.kind)).toEqual(['browser', 'dns', 'nginx']);
  expect(r.stops[2]?.detail).toBe('HTTP 80');
  expect(r.problem).toBeNull();
});

test('macOS answers .localhost by itself, so that address skips the DNS stop', () => {
  const r = route({ site: site({ domain: 'shop.localhost' }), services: withState('dns', 'stopped') });
  expect(r.stops.map((s) => s.kind)).toEqual(['browser', 'nginx', 'php', 'mysql']);
  expect(r.problem).toBeNull();
});

test('without a site the route shows the environment for any address of the first suffix', () => {
  const r = route({ site: null });
  expect(r.address).toBe('*.test');
  expect(r.stops).toHaveLength(5);
  expect(r.problem).toBeNull();
});

test('MySQL is left out when it is not installed: a site may live without a database', () => {
  const r = route({ services: running.filter((s) => s.id !== 'mysql-8.4') });
  expect(r.stops.map((s) => s.kind)).toEqual(['browser', 'dns', 'nginx', 'php']);
  expect(r.problem).toBeNull();
});

test('a service on its way up is waited for, not reported as a problem', () => {
  const r = route({ services: withState('nginx', 'starting') });
  expect(r.reach).toBe(1);
  expect(r.moving).toBe(true);
  expect(r.problem).toBeNull();
});

test('everything runs but the project folder is gone: the request ends at Nginx', () => {
  const r = route({ site: site({}, { folderExists: false }) });
  expect(r.reach).toBe(2);
  expect(r.problem).toEqual({ at: 'folder', reason: 'missing', name: 'Shop' });
});

test('a non-standard port is part of the address the user has to type', () => {
  const r = route({ site: site({}, { url: 'https://shop.test:8443' }), ports: { ...ports, https: 8443 } });
  expect(r.address).toBe('shop.test:8443');
  expect(r.stops[2]?.detail).toBe('HTTPS 8443');
});
