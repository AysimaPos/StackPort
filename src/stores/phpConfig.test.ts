import { mockIPC } from '@tauri-apps/api/mocks';
import { installedPhpSeries, usePhpConfigStore } from './phpConfig';
import type { PhpConfigView } from '../types';

const view = (series: string): PhpConfigView => ({
  series,
  version: `${series}.1`,
  iniPath: `/root/config/php/${series}/php.ini`,
  fpmPath: `/root/config/php/${series}/php-fpm.conf`,
  ini: 'memory_limit = 512M\n',
  settings: {
    memoryLimit: '512M', uploadMaxFilesize: '256M', postMaxSize: '256M', maxExecutionTime: 300,
    maxInputVars: 5000, displayErrors: true, errorReporting: 'E_ALL', timezone: 'Europe/Istanbul',
    opcacheEnable: true, opcacheValidateTimestamps: true,
  },
  fpm: '[www]\npm = dynamic\n',
  pool: { pm: 'dynamic', maxChildren: 10, startServers: 2, minSpareServers: 1, maxSpareServers: 3, maxRequests: 500, requestTerminateTimeout: 300 },
  extensions: ['Core'],
  running: true,
});

const catalog = [
  { id: 'php', name: 'PHP', kind: 'runtime', updates: [], newSeries: [], versions: [
    { version: '8.3.33', series: '8.3', isDefault: false, lts: false, installed: true, path: '/x' },
    { version: '8.4.24', series: '8.4', isDefault: true, lts: false, installed: true, path: '/y' },
    { version: '8.5.9', series: '8.5', isDefault: false, lts: false, installed: false, path: null },
  ] },
];

beforeEach(() => usePhpConfigStore.setState({ series: [], selected: null, view: null, loading: false, saving: false }));

test('installedPhpSeries lists installed series newest first', () => {
  expect(installedPhpSeries(catalog as never)).toEqual(['8.4', '8.3']);
});

test('loadSeries selects the newest series and loads its view', async () => {
  const calls: string[] = [];
  mockIPC((cmd, args) => {
    calls.push(cmd);
    if (cmd === 'packages_catalog') return catalog;
    if (cmd === 'php_get_config') return view((args as { series: string }).series);
    return undefined;
  });
  await usePhpConfigStore.getState().loadSeries();
  expect(usePhpConfigStore.getState().series).toEqual(['8.4', '8.3']);
  expect(usePhpConfigStore.getState().selected).toBe('8.4');
  expect(usePhpConfigStore.getState().view?.version).toBe('8.4.1');
  await usePhpConfigStore.getState().select('8.3');
  expect(usePhpConfigStore.getState().view?.series).toBe('8.3');
  expect(calls.filter((c) => c === 'php_get_config')).toHaveLength(2);
});

// Plan 02b backlog: the DTO used to type `pm` as a three-member union while the backend reads
// whatever the pool file says. A hand-edited php-fpm.conf can hold any word, and the view has to
// survive it — `php_save_pool`'s validator is what refuses an unknown value, on save.
test('a pool whose pm came from a hand-edited file loads unchanged', async () => {
  mockIPC((cmd, args) => {
    if (cmd === 'packages_catalog') return catalog;
    if (cmd === 'php_get_config') {
      const v = view((args as { series: string }).series);
      return { ...v, pool: { ...v.pool, pm: 'ondemand' } };
    }
    return undefined;
  });
  await usePhpConfigStore.getState().loadSeries();
  expect(usePhpConfigStore.getState().view?.pool.pm).toBe('ondemand');
  usePhpConfigStore.setState({ view: { ...view('8.4'), pool: { ...view('8.4').pool, pm: 'apache-ish' } } });
  expect(usePhpConfigStore.getState().view?.pool.pm).toBe('apache-ish');
});

test('a save replaces the view and clears saving even when it fails', async () => {
  usePhpConfigStore.setState({ selected: '8.4', view: view('8.4') });
  mockIPC((cmd) => {
    if (cmd === 'php_save_settings') return { view: { ...view('8.4'), ini: 'memory_limit = 1G\n' }, output: '', reloaded: true, reloadError: null };
    if (cmd === 'php_save_ini') return Promise.reject({ kind: 'configInvalid', message: 'php.ini geçersiz', details: 'PHP: syntax error' });
    return undefined;
  });
  const result = await usePhpConfigStore.getState().saveSettings(view('8.4').settings);
  expect(result.reloaded).toBe(true);
  expect(usePhpConfigStore.getState().view?.ini).toBe('memory_limit = 1G\n');
  await expect(usePhpConfigStore.getState().saveIni('bad')).rejects.toMatchObject({ kind: 'configInvalid' });
  expect(usePhpConfigStore.getState().saving).toBe(false);
  expect(usePhpConfigStore.getState().view?.ini).toBe('memory_limit = 1G\n');
});

test('a failed select puts the previous series back and keeps its view', async () => {
  usePhpConfigStore.setState({ series: ['8.4', '8.3'], selected: '8.4', view: view('8.4') });
  mockIPC((cmd, args) =>
    cmd === 'php_get_config' && (args as { series: string }).series === '8.3'
      ? Promise.reject({ kind: 'io', message: 'php.ini okunamadı' })
      : undefined,
  );
  await expect(usePhpConfigStore.getState().select('8.3')).rejects.toMatchObject({ kind: 'io' });
  expect(usePhpConfigStore.getState().selected).toBe('8.4');
  expect(usePhpConfigStore.getState().view?.series).toBe('8.4');
  expect(usePhpConfigStore.getState().loading).toBe(false);
});
