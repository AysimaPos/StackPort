import { mockIPC } from '@tauri-apps/api/mocks';
import { ipc, IpcError, toIpcError } from './ipc';

test('catalog info and refresh are pinned by command name', async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    return { source: 'remote', fetchedAt: null, url: 'https://example.com/m.json' };
  });
  const info = await ipc.packagesCatalogInfo();
  await ipc.packagesRefreshCatalog();
  expect(info.source).toBe('remote');
  expect(calls).toEqual([
    ['packages_catalog_info', {}],
    ['packages_refresh_catalog', {}],
  ]);
});

test('maps command results', async () => {
  mockIPC((cmd) => {
    if (cmd === 'packages_catalog') return [{ id: 'php', name: 'PHP', kind: 'runtime', versions: [] }];
    return undefined;
  });
  const catalog = await ipc.packagesCatalog();
  expect(catalog[0]?.id).toBe('php');
});

test('wraps backend errors into IpcError', async () => {
  mockIPC((cmd) => {
    if (cmd === 'packages_install')
      throw { kind: 'alreadyInstalled', message: 'PHP 8.4.24 zaten kurulu', hint: 'x' };
    return undefined;
  });
  await expect(ipc.packagesInstall('php', '8.4.24')).rejects.toBeInstanceOf(IpcError);
  await expect(ipc.packagesInstall('php', '8.4.24')).rejects.toMatchObject({
    kind: 'alreadyInstalled',
    hint: 'x',
  });
});

test('passes camelCase args', async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    return undefined;
  });
  await ipc.packagesUninstall('php', '8.4.24', true);
  await ipc.packagesUpdate('php', '8.4.29');
  expect(calls[1]).toEqual(['packages_update', { id: 'php', version: '8.4.29' }]);
  expect(calls[0]).toEqual(['packages_uninstall', { id: 'php', version: '8.4.24', purgeData: true }]);
});

test('preserves the message from plain Error instances', () => {
  const err = toIpcError(new Error('patladı'));
  expect(err.kind).toBe('internal');
  expect(err.message).toBe('patladı');
});

test('service and log commands pass the expected args', async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'services_list') return [];
    if (cmd === 'logs_read') return { text: 'x', nextOffset: 1, size: 1, truncated: false };
    return undefined;
  });
  await ipc.servicesSetAutostart('nginx', true);
  await ipc.logsRead('site:shop:access', 10, 1024);
  await ipc.servicesStart('php-8.4');
  expect(calls[0]).toEqual(['services_set_autostart', { id: 'nginx', enabled: true }]);
  expect(calls[1]).toEqual(['logs_read', { source: 'site:shop:access', offset: 10, maxBytes: 1024 }]);
  expect(calls[2]).toEqual(['services_start', { id: 'php-8.4' }]);
});

test('config commands pass camelCase arguments', async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    return {};
  });
  await ipc.phpSaveSettings('8.4', { memoryLimit: '1G' } as never);
  await ipc.phpSaveIni('8.4', 'x');
  await ipc.phpSavePool('8.4', { pm: 'dynamic' } as never);
  await ipc.phpResetIni('8.4');
  await ipc.phpGetConfig('8.4');
  await ipc.nginxSaveSettings({ workerProcesses: 2 } as never);
  await ipc.nginxSaveCustomHttp('# x');
  await ipc.nginxGetConfig();
  expect(calls).toEqual([
    ['php_save_settings', { series: '8.4', settings: { memoryLimit: '1G' } }],
    ['php_save_ini', { series: '8.4', text: 'x' }],
    ['php_save_pool', { series: '8.4', pool: { pm: 'dynamic' } }],
    ['php_reset_ini', { series: '8.4' }],
    ['php_get_config', { series: '8.4' }],
    ['nginx_save_settings', { settings: { workerProcesses: 2 } }],
    ['nginx_save_custom_http', { text: '# x' }],
    ['nginx_get_config', {}], // mockIPC normalizes the omitted args to {}
  ]);
});

test('systemOpenTerminal resolves the site id on the backend, not a path', async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    return undefined;
  });
  await ipc.systemOpenTerminal('shop');
  expect(calls).toEqual([['system_open_terminal', { id: 'shop' }]]);
});

test('mysql commands pass camelCase arguments and the reserved "new" parameter', async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    return {};
  });
  await ipc.mysqlGetView();
  await ipc.mysqlSaveSettings({ maxConnections: 80 } as never);
  await ipc.mysqlSaveCnf('[mysqld]\n');
  await ipc.mysqlChangeRootPassword('old', 'fresh');
  await ipc.mysqlResetRootPassword('fresh');
  await ipc.mysqlDatabases();
  await ipc.mysqlCreateDatabase('shop');
  await ipc.mysqlDropDatabase('shop');
  expect(calls).toEqual([
    ['mysql_get_view', {}],
    ['mysql_save_settings', { settings: { maxConnections: 80 } }],
    ['mysql_save_cnf', { text: '[mysqld]\n' }],
    ['mysql_change_root_password', { current: 'old', new: 'fresh' }],
    ['mysql_reset_root_password', { new: 'fresh' }],
    ['mysql_databases', {}],
    ['mysql_create_database', { name: 'shop' }],
    ['mysql_drop_database', { name: 'shop' }],
  ]);
});

// The wire contract for everything Plan 06 added: one row per wrapper, so a renamed command or a
// renamed argument fails here rather than at runtime in front of the user. The calls are made in
// table order and `mockIPC` records them synchronously, so `calls` and the table line up.
test('every Plan 06 command pins its name and its argument names', async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    return {};
  });
  const patch = { theme: 'dark' } as never;
  const options = { keepWww: false, confirmation: 'StackPort' };
  const table: Array<[Promise<unknown>, [string, unknown]]> = [
    [ipc.settingsGet(), ['settings_get', {}]],
    [ipc.settingsView(), ['settings_view', {}]],
    [ipc.settingsPreview(patch), ['settings_preview', { patch }]],
    [ipc.settingsUpdate(patch), ['settings_update', { patch }]],
    [ipc.settingsSetLoginItem(true), ['settings_set_login_item', { enabled: true }]],
    [ipc.settingsSetPathIntegration(false), ['settings_set_path_integration', { enabled: false }]],
    [ipc.settingsRerunSetup(), ['settings_rerun_setup', {}]],
    [ipc.settingsUninstallPlan(options), ['settings_uninstall_plan', { options }]],
    [ipc.settingsUninstall(options), ['settings_uninstall', { options }]],
    [ipc.doctorRun(), ['doctor_run', {}]],
    [ipc.doctorFix('stopProcess', '4242'), ['doctor_fix', { fix: 'stopProcess', key: '4242' }]],
    // `null` travels as an explicit argument: the Rust side takes `Option<String>`.
    [ipc.doctorFix('trustCa', null), ['doctor_fix', { fix: 'trustCa', key: null }]],
    [ipc.appShowWindow(), ['app_show_window', {}]],
    [ipc.appQuit(), ['app_quit', {}]],
    [ipc.setupSkipStep('dns'), ['setup_skip_step', { step: 'dns' }]],
  ];
  await Promise.all(table.map(([sent]) => sent));
  expect(calls).toEqual(table.map(([, row]) => row));
});
