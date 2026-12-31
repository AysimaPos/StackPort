import { mockIPC } from '@tauri-apps/api/mocks';
import type { MysqlView, ServiceStatus } from '../../types';

export const view: MysqlView = {
  installed: true,
  series: '8.4',
  version: '8.4.11',
  running: true,
  port: 3306,
  dataDirSize: 123456,
  connection: {
    host: '127.0.0.1',
    port: 3306,
    user: 'root',
    passwordSet: false,
    socket: '/r/run/mysql.sock',
    envSnippet:
      'DB_CONNECTION=mysql\nDB_HOST=127.0.0.1\nDB_PORT=3306\nDB_DATABASE=\nDB_USERNAME=root\nDB_PASSWORD=\n',
  },
  cnfPath: '/r/config/mysql/8.4/my.cnf',
  cnf: '[mysqld]\nmax_connections = 50\n',
  settings: {
    innodbBufferPoolSize: '256M',
    maxConnections: 50,
    innodbFlushLogAtTrxCommit: 2,
    performanceSchema: false,
  },
  databases: [
    { name: 'mysql', sizeMb: 2.1, system: true },
    { name: 'shop', sizeMb: 0, system: false },
  ],
  databasesError: null,
  phpmyadminUrl: 'http://phpmyadmin.localhost',
  restartRequired: false,
};

export const mysqlStatus: ServiceStatus = {
  id: 'mysql-8.4',
  name: 'MySQL 8.4.11',
  kind: 'mysql',
  version: '8.4.11',
  state: 'running',
  pid: 77,
  startedAt: null,
  message: null,
  error: null,
  autostart: true,
  endpoint: '127.0.0.1:3306',
  restarts: 0,
  supportsReload: false,
};

export type Handler = (args: unknown) => unknown;

export function mock(
  handlers: Record<string, Handler>,
  current: MysqlView = view,
  status: ServiceStatus = mysqlStatus,
) {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'mysql_get_view') return current;
    if (cmd === 'services_list') return [status];
    return handlers[cmd]?.(args);
  });
  return calls;
}

export const originalClipboard = navigator.clipboard;
