import { mockIPC } from '@tauri-apps/api/mocks';
import type { PhpConfigView } from '../../types';

export const view = (series: string): PhpConfigView => ({
  series,
  version: `${series}.1`,
  iniPath: `/root/config/php/${series}/php.ini`,
  fpmPath: `/root/config/php/${series}/php-fpm.conf`,
  ini: 'memory_limit = 512M\n',
  settings: {
    memoryLimit: '512M',
    uploadMaxFilesize: '256M',
    postMaxSize: '256M',
    maxExecutionTime: 300,
    maxInputVars: 5000,
    displayErrors: true,
    errorReporting: 'E_ALL',
    timezone: 'Europe/Istanbul',
    opcacheEnable: true,
    opcacheValidateTimestamps: true,
  },
  fpm: '[www]\npm = dynamic\n',
  pool: {
    pm: 'dynamic',
    maxChildren: 10,
    startServers: 2,
    minSpareServers: 1,
    maxSpareServers: 3,
    maxRequests: 500,
    requestTerminateTimeout: 300,
  },
  extensions: ['Core', 'mbstring'],
  running: true,
});

export const catalog = [
  {
    id: 'php',
    name: 'PHP',
    kind: 'runtime',
    updates: [], newSeries: [],
    versions: [
      { version: '8.3.33', series: '8.3', isDefault: false, lts: false, installed: true, path: '/x' },
      { version: '8.4.24', series: '8.4', isDefault: true, lts: false, installed: true, path: '/y' },
    ],
  },
];

export type Handler = (args: unknown) => unknown;

export function mock(handlers: Record<string, Handler>) {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'packages_catalog') return catalog;
    if (cmd === 'php_get_config') return view((args as { series: string }).series);
    return handlers[cmd]?.(args);
  });
  return calls;
}
