import { shop, sitesView } from '../../features/dashboard/DashboardPage.fixtures';
import type { ServiceState, ServiceStatus } from '../../types';
import { matchCommands, paletteCommands } from './commands';

const service = (id: string, name: string, state: ServiceState) => ({ id, name, state }) as ServiceStatus;
const input = {
  services: [service('nginx', 'Nginx 1.30.9', 'running'), service('php-8.4', 'PHP-FPM 8.4', 'stopped')],
  sites: sitesView,
};
const titles = (query: string, over = {}) =>
  matchCommands(paletteCommands({ ...input, ...over }), query).map((c) => c.title);

test('an empty query lists every page first, then sites, then services', () => {
  const all = titles('');
  expect(all[0]).toBe('Panel');
  expect(all).toContain('Ayarlar');
  expect(all.indexOf('Shop sitesini aç')).toBeGreaterThan(all.indexOf('Doctor'));
  expect(all.indexOf('Nginx 1.30.9: Durdur')).toBeGreaterThan(all.indexOf('Shop sitesini aç'));
});

test('a service offers only what its state allows', () => {
  expect(titles('nginx 1')).toEqual(['Nginx 1.30.9: Durdur', 'Nginx 1.30.9: Yeniden başlat']);
  expect(titles('fpm')).toEqual(['PHP-FPM 8.4: Başlat']);
  expect(titles('fpm', { services: [service('php-8.4', 'PHP-FPM 8.4', 'starting')] })).toEqual([]);
});

test('a site cannot be opened while Nginx does not answer', () => {
  expect(titles('shop')).toEqual(['Shop sitesini aç']);
  // The live service state wins over the site list, which was read some time ago.
  expect(titles('shop', { services: [service('nginx', 'Nginx', 'stopped')] })).toEqual([]);
  expect(titles('shop', { services: [], sites: { ...sitesView, nginxRunning: false } })).toEqual([]);
  expect(titles('shop', { sites: null })).toEqual([]);
});

test('a site is found by its address too', () => {
  expect(titles(shop.site.domain)).toEqual(['Shop sitesini aç']);
});

test('letters are matched the way a Turkish user types them, with or without the dots', () => {
  expect(titles('SITELER')).toContain('Siteler');
  expect(titles('siteler')).toContain('Siteler');
  expect(titles('yeniden baslat')).toEqual(['Nginx 1.30.9: Yeniden başlat']);
  expect(titles('  nginx   durdur ')).toEqual(['Nginx 1.30.9: Durdur']);
  expect(titles('yok böyle bir şey')).toEqual([]);
});
