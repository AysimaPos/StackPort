/**
 * One builder per sites DTO, shared by every test that needs a `Site`, a `SiteView`, a
 * `SitesView` or a `DoctorReport`.
 *
 * Before this module five test files each spelled out their own `SiteView` literal — thirteen
 * fields, plus a nested `Site` of twelve — so adding a field to either Rust struct meant editing
 * five files by hand, and a fixture that drifted made two of them disagree about what "the"
 * site looks like. Every builder takes a `Partial<T>` of overrides, so a test names only the
 * fields it is actually about.
 *
 * Test-only, but an ordinary module under `src/`: `vite` and `tsc` already include it, so
 * nothing in the build configuration changes.
 */
import type { DoctorReport, Finding, Site, SiteView, SitesView } from '../types';

/** The reference project: a Laravel checkout with an alias, TLS and forced HTTPS. */
export function makeSite(over: Partial<Site> = {}): Site {
  return {
    id: 'shop',
    name: 'Shop',
    domain: 'shop.test',
    aliases: ['www.shop.test'],
    path: '/projects/shop',
    publicPath: 'public',
    kind: 'laravel',
    php: '8.4',
    ssl: true,
    forceHttps: true,
    maxBodySize: '256m',
    createdAt: '2026-09-17T09:00:00Z',
    ...over,
  };
}

/**
 * A healthy `SiteView` around [[makeSite]]. `site` overrides replace the whole nested object,
 * so pass `makeSite({ … })` when only part of it should change.
 */
export function makeSiteView(over: Partial<SiteView> = {}): SiteView {
  const site = over.site ?? makeSite();
  return {
    site,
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
    ...over,
  };
}

/** Everything installed and running, with whichever sites the caller passes. */
export function makeSitesView(over: Partial<SitesView> = {}): SitesView {
  return {
    sites: [makeSiteView()],
    tlds: ['test'],
    phpSeries: ['8.3', '8.4'],
    defaultPhp: '8.4',
    wwwDir: '/Applications/StackPort/www',
    nginxInstalled: true,
    nginxRunning: true,
    composerInstalled: true,
    mysqlRunning: true,
    ...over,
  };
}

/** A doctor report for `shop`. `check` has no sensible default, so it stays required. */
export function makeFinding(over: Partial<Finding> & Pick<Finding, 'check'>): Finding {
  return {
    severity: 'warn',
    title: 'Başlık',
    detail: 'Ayrıntı',
    fixable: false,
    command: null,
    ...over,
  };
}

export function makeReport(over: Partial<DoctorReport> = {}): DoctorReport {
  return {
    siteId: 'shop',
    findings: [],
    checkedAt: '2026-09-17T12:40:00+03:00',
    ...over,
  };
}
