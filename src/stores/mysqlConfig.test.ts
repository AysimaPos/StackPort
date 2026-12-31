import { mockIPC } from '@tauri-apps/api/mocks';
import { useMysqlConfigStore } from './mysqlConfig';
import type { MysqlView } from '../types';

const view: MysqlView = {
  installed: true, series: '8.4', version: '8.4.11', running: true, port: 3306, dataDirSize: 123456,
  connection: { host: '127.0.0.1', port: 3306, user: 'root', passwordSet: false, socket: '/r/run/mysql.sock', envSnippet: 'DB_CONNECTION=mysql\n' },
  cnfPath: '/r/config/mysql/8.4/my.cnf', cnf: '[mysqld]\nmax_connections = 50\n',
  settings: { innodbBufferPoolSize: '256M', maxConnections: 50, innodbFlushLogAtTrxCommit: 2, performanceSchema: false },
  databases: [{ name: 'mysql', sizeMb: 2.1, system: true }, { name: 'shop', sizeMb: 0, system: false }],
  databasesError: null,
  phpmyadminUrl: 'http://phpmyadmin.localhost',
  restartRequired: false,
};

beforeEach(() => useMysqlConfigStore.setState({ view: null, saving: false }));

test('load, saves and database calls update the view', async () => {
  mockIPC((cmd, args) => {
    if (cmd === 'mysql_get_view') return view;
    if (cmd === 'mysql_save_settings') return { view: { ...view, settings: (args as { settings: MysqlView['settings'] }).settings }, output: '', restartRequired: true };
    if (cmd === 'mysql_save_cnf') return Promise.reject({ kind: 'configInvalid', message: 'my.cnf geçersiz', details: '[ERROR] Wrong group' });
    if (cmd === 'mysql_change_root_password') return { ...view, connection: { ...view.connection, passwordSet: true } };
    if (cmd === 'mysql_create_database') return [...(view.databases ?? []), { name: (args as { name: string }).name, sizeMb: 0, system: false }];
    if (cmd === 'mysql_drop_database') return (view.databases ?? []).filter((d) => d.name !== (args as { name: string }).name);
    if (cmd === 'mysql_databases') return view.databases;
    return undefined;
  });
  const s = useMysqlConfigStore.getState();
  await s.load();
  expect(useMysqlConfigStore.getState().view?.version).toBe('8.4.11');
  const r = await s.saveSettings({ ...view.settings, maxConnections: 80 });
  expect(r.restartRequired).toBe(true);
  expect(useMysqlConfigStore.getState().view?.settings.maxConnections).toBe(80);
  await expect(s.saveCnf('bad')).rejects.toMatchObject({ kind: 'configInvalid' });
  expect(useMysqlConfigStore.getState().saving).toBe(false);
  await s.changePassword('', 'x');
  expect(useMysqlConfigStore.getState().view?.connection.passwordSet).toBe(true);
  await s.createDatabase('blog');
  expect(useMysqlConfigStore.getState().view?.databases?.map((d) => d.name)).toEqual(['mysql', 'shop', 'blog']);
  await s.dropDatabase('shop');
  expect(useMysqlConfigStore.getState().view?.databases?.map((d) => d.name)).toEqual(['mysql']);
  await s.refreshDatabases();
  expect(useMysqlConfigStore.getState().view?.databases?.length).toBe(2);
});
