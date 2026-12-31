import type { SitesView, SiteView } from '../../types';
import {
  checkDraft,
  constraintMinSeries,
  draftOf,
  normalizeDomain,
  olderThan,
  toForm,
  type Draft,
} from './siteForm';

const shop: SiteView = {
  site: {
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
  },
  url: 'https://shop.test',
  httpUrl: 'http://shop.test',
  httpsUrl: 'https://shop.test',
  folderExists: true,
  phpInstalled: true,
  phpEffective: '8.4',
  certDaysLeft: 380,
  confPath: '/c/20-shop.conf',
  customDir: '/c/shop.custom',
  accessLogId: 'site:shop:access',
  errorLogId: 'site:shop:error',
  laravelLogId: 'site:shop:laravel',
};

const docs: SiteView = {
  ...shop,
  site: { ...shop.site, id: 'docs', name: 'Docs', domain: 'docs.test', aliases: [] },
  url: 'http://docs.test',
};

const view: SitesView = {
  sites: [shop, docs],
  tlds: ['test'],
  phpSeries: ['8.3', '8.4'],
  defaultPhp: '8.4',
  wwwDir: '/Applications/StackPort/www',
  nginxInstalled: true,
  nginxRunning: true,
  composerInstalled: true,
  mysqlRunning: true,
};

const viewWith = (over: Partial<SitesView>): SitesView => ({ ...view, ...over });

const draft = (over: Partial<Draft> = {}): Draft => ({
  name: 'Shop',
  domain: 'fresh.test',
  aliases: '',
  path: '/projects/fresh',
  publicPath: 'public',
  kind: 'laravel',
  php: '8.4',
  ssl: true,
  forceHttps: true,
  maxBodySize: '256m',
  ...over,
});

test('normalizeDomain trims, lower-cases and drops one trailing dot', () => {
  expect(normalizeDomain('  SHOP.Test.  ')).toBe('shop.test');
  expect(normalizeDomain('shop.test')).toBe('shop.test');
  // Only *one* trailing dot is a legal FQDN root; a second one is a typo the domain rule refuses.
  expect(normalizeDomain('shop.test..')).toBe('shop.test.');
});

test('a domain has to end in a configured suffix or in .localhost', () => {
  const v = viewWith({ tlds: ['test', 'localdev'] });
  const invalid = (domain: string) => checkDraft(draft({ domain }), v, null).domainInvalid;
  expect(invalid('new.test')).toBe(false);
  expect(invalid('new.localdev')).toBe(false);
  expect(invalid('new.localhost')).toBe(false);
  expect(invalid('deep.sub.test')).toBe(false);
  expect(invalid('ok.test.')).toBe(false);
  expect(invalid('new.dev')).toBe(true);
  expect(invalid('new')).toBe(true);
  expect(invalid('a..test')).toBe(true);
  expect(invalid('-bad.test')).toBe(true);
  expect(invalid('bad_name.test')).toBe(true);
  expect(invalid('')).toBe(true);
  expect(checkDraft(draft(), v, null).suffixes).toEqual(['test', 'localdev', 'localhost']);
  // `localhost` is offered once even when it is also a configured TLD.
  expect(checkDraft(draft(), viewWith({ tlds: ['test', 'localhost'] }), null).suffixes).toEqual([
    'test',
    'localhost',
  ]);
});

test('a domain another site uses as its domain or alias is taken, but its own is not', () => {
  const taken = (domain: string, initial: SiteView | null) =>
    checkDraft(draft({ domain }), view, initial).domainTaken;
  expect(taken('shop.test', null)).toBe(true);
  expect(taken('WWW.Shop.test', null)).toBe(true);
  expect(taken('fresh.test', null)).toBe(false);
  expect(taken('shop.test', shop)).toBe(false);
  expect(taken('www.shop.test', shop)).toBe(false);
  expect(taken('docs.test', shop)).toBe(true);
});

test('a public folder has to be relative and free of a .. segment', () => {
  const invalid = (publicPath: string) => checkDraft(draft({ publicPath }), view, null).publicPathInvalid;
  expect(invalid('')).toBe(false);
  expect(invalid('public')).toBe(false);
  expect(invalid('web/public')).toBe(false);
  expect(invalid('..hidden')).toBe(false);
  expect(invalid('/public')).toBe(true);
  expect(invalid('../public')).toBe(true);
  expect(invalid('web/../../etc')).toBe(true);
});

test('an upload size is digits with an optional k, m or g', () => {
  const invalid = (maxBodySize: string) => checkDraft(draft({ maxBodySize }), view, null).sizeInvalid;
  for (const ok of ['0', '256m', '1g', '100K', '64M', '2G', ' 256m ']) expect(invalid(ok)).toBe(false);
  for (const bad of ['', 'm', '256mb', '1.5g', '10 m', '-1', '256mm']) expect(invalid(bad)).toBe(true);
});

test('a non-static site needs an installed PHP series', () => {
  const missing = (over: Partial<Draft>) => checkDraft(draft(over), view, null).phpMissing;
  expect(missing({ php: '8.4' })).toBe(false);
  expect(missing({ php: '8.1' })).toBe(true);
  expect(missing({ php: null })).toBe(true);
  expect(missing({ kind: 'php', php: '8.3' })).toBe(false);
  expect(missing({ kind: 'static', php: null })).toBe(false);
  expect(checkDraft(draft({ kind: 'static', php: null }), viewWith({ phpSeries: [] }), null).valid).toBe(
    true,
  );
  expect(checkDraft(draft({ php: null }), viewWith({ phpSeries: [] }), null).valid).toBe(false);
});

test('a draft is only valid once its folder, name and every field pass', () => {
  expect(checkDraft(draft(), view, null).valid).toBe(true);
  expect(checkDraft(draft({ path: '  ' }), view, null).valid).toBe(false);
  expect(checkDraft(draft({ name: '  ' }), view, null).valid).toBe(false);
  expect(checkDraft(draft({ domain: 'shop.test' }), view, null).valid).toBe(false);
  expect(checkDraft(draft({ publicPath: '/x' }), view, null).valid).toBe(false);
  expect(checkDraft(draft({ maxBodySize: 'x' }), view, null).valid).toBe(false);
});

test('toForm posts the normalised payload', () => {
  const d = draft({
    name: '  Shop  ',
    domain: ' SHOP.Test. ',
    aliases: ' WWW.Shop.test. , shop.test, www.shop.test , ',
    path: ' /projects/shop ',
    publicPath: ' public ',
    maxBodySize: ' 256m ',
  });
  expect(toForm(d, checkDraft(d, view, shop))).toEqual({
    name: 'Shop',
    domain: 'shop.test',
    // Lower-cased, de-duplicated, and the one that only repeats the domain is dropped.
    aliases: ['www.shop.test'],
    path: '/projects/shop',
    publicPath: 'public',
    kind: 'laravel',
    php: '8.4',
    ssl: true,
    forceHttps: true,
    maxBodySize: '256m',
  });
});

test('a static site posts no series and SSL off posts no redirect', () => {
  const stat = draft({ kind: 'static', php: '8.4' });
  expect(toForm(stat, checkDraft(stat, view, null)).php).toBeNull();
  const plain = draft({ ssl: false, forceHttps: true });
  const form = toForm(plain, checkDraft(plain, view, null));
  expect(form.ssl).toBe(false);
  expect(form.forceHttps).toBe(false);
});

test('constraintMinSeries reads the lowest lower bound and never an upper bound', () => {
  expect(constraintMinSeries('^8.2')).toBe('8.2');
  expect(constraintMinSeries('~8.3.0')).toBe('8.3');
  expect(constraintMinSeries('8.1.*')).toBe('8.1');
  expect(constraintMinSeries('8')).toBe('8.0');
  expect(constraintMinSeries('>= 8.1')).toBe('8.1');
  expect(constraintMinSeries('>=7.2.5 || ^8.0')).toBe('7.2');
  expect(constraintMinSeries('>=8.1 <8.4')).toBe('8.1');
  expect(constraintMinSeries('>=8.1 <= 8.4')).toBe('8.1');
  // An upper bound is a ceiling, not a floor: on its own it states no minimum at all.
  expect(constraintMinSeries('<8.3')).toBeNull();
  expect(constraintMinSeries('<= 8.2')).toBeNull();
  expect(constraintMinSeries('*')).toBeNull();
  expect(constraintMinSeries('')).toBeNull();
});

test('olderThan compares series as numbers, not as text', () => {
  expect(olderThan('8.4', '8.5')).toBe(true);
  expect(olderThan('7.9', '8.0')).toBe(true);
  expect(olderThan('8.4', '8.4')).toBe(false);
  expect(olderThan('8.10', '8.9')).toBe(false);
  expect(olderThan('9.0', '8.9')).toBe(false);
});

test('draftOf starts an add blank and mirrors the site it edits', () => {
  expect(draftOf(null, view)).toEqual({
    name: '',
    domain: '',
    aliases: '',
    path: '',
    publicPath: '',
    kind: 'laravel',
    php: '8.4',
    ssl: true,
    forceHttps: true,
    maxBodySize: '256m',
  });
  expect(draftOf(null, viewWith({ defaultPhp: null })).php).toBe('8.3');
  expect(draftOf(null, viewWith({ defaultPhp: null, phpSeries: [] })).php).toBeNull();
  expect(draftOf(shop, view)).toMatchObject({
    name: 'Shop',
    domain: 'shop.test',
    aliases: 'www.shop.test',
    path: '/projects/shop',
    kind: 'laravel',
    php: '8.4',
  });
});
