import { mockIPC } from '@tauri-apps/api/mocks';
import { useJobsStore } from './jobs';
import { useSettingsStore } from './settings';
import { useSetupStore } from './setup';
import type { SettingsView } from '../types';
import { config, result, view } from './settings.fixtures';

beforeEach(() => {
  useSettingsStore.setState({
    config: null,
    view: null,
    saving: false,
    pending: [],
    uninstallResults: [],
    uninstallRun: null,
  });
  useJobsStore.setState({ jobs: {}, order: [] });
});

test('loadView keeps both the view and the plain config', async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    return cmd === 'settings_view' ? view : undefined;
  });
  await useSettingsStore.getState().loadView();
  expect(calls).toEqual([['settings_view', {}]]);
  expect(useSettingsStore.getState().view?.rootPath).toBe('/Applications/StackPort');
  // Three files outside the Settings page read `config` directly; `loadView` must keep it fed.
  expect(useSettingsStore.getState().config).toEqual(config);
});

test('preview passes the patch through without saving', async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    return cmd === 'settings_preview'
      ? [{ kind: 'mysqlCnfPort', detail: '3306 → 3307', needsAdmin: false }]
      : undefined;
  });
  useSettingsStore.setState({ view, config });
  const consequences = await useSettingsStore.getState().preview({ ports: { mysql: 3307 } });
  expect(calls).toEqual([['settings_preview', { patch: { ports: { mysql: 3307 } } }]]);
  expect(consequences).toHaveLength(1);
  expect(useSettingsStore.getState().view).toBe(view);
  expect(useSettingsStore.getState().config).toBe(config);
});

test('update replaces the view and remembers what is pending', async () => {
  const saved: SettingsView = { ...view, config: { ...config, ports: { ...config.ports, http: 8080 } } };
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    return cmd === 'settings_update'
      ? result(saved, [{ kind: 'resolverRewrite', reason: 'Yönetici izni verilmedi', cancelled: true }])
      : undefined;
  });
  useSettingsStore.setState({ view, config });
  const out = await useSettingsStore.getState().update({ ports: { http: 8080 } });
  expect(calls).toEqual([['settings_update', { patch: { ports: { http: 8080 } } }]]);
  expect(out.applied).toEqual(['nginxRerender']);
  expect(useSettingsStore.getState().view).toEqual(saved);
  expect(useSettingsStore.getState().config?.ports.http).toBe(8080);
  expect(useSettingsStore.getState().pending).toEqual([
    { kind: 'resolverRewrite', reason: 'Yönetici izni verilmedi', cancelled: true },
  ]);
  expect(useSettingsStore.getState().saving).toBe(false);
});

test('saving is true during a mutating call and false again after a rejection, leaving the view untouched', async () => {
  let rejectUpdate: (e: unknown) => void = () => undefined;
  mockIPC((cmd) =>
    cmd === 'settings_update'
      ? new Promise((_resolve, reject) => {
          rejectUpdate = reject;
        })
      : undefined,
  );
  useSettingsStore.setState({ view, config });
  const inFlight = useSettingsStore.getState().update({ ports: { http: 8080 } });
  expect(useSettingsStore.getState().saving).toBe(true);
  rejectUpdate({ kind: 'adminCancelled', message: 'Yönetici izni verilmedi' });
  await expect(inFlight).rejects.toMatchObject({ kind: 'adminCancelled' });
  expect(useSettingsStore.getState().saving).toBe(false);
  expect(useSettingsStore.getState().view).toBe(view);
  expect(useSettingsStore.getState().config).toBe(config);
});

test('setLoginItem and setPathIntegration send a boolean and replace the view', async () => {
  const enabled: SettingsView = { ...view, loginItem: { supported: true, enabled: true, reason: null } };
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'settings_set_login_item') return enabled;
    if (cmd === 'settings_set_path_integration') return view;
    return undefined;
  });
  useSettingsStore.setState({ view, config });
  await useSettingsStore.getState().setLoginItem(true);
  expect(calls[0]).toEqual(['settings_set_login_item', { enabled: true }]);
  expect(useSettingsStore.getState().view?.loginItem.enabled).toBe(true);
  await useSettingsStore.getState().setPathIntegration(false);
  expect(calls[1]).toEqual(['settings_set_path_integration', { enabled: false }]);
  expect(useSettingsStore.getState().view).toEqual(view);
});

test('rerunSetup reopens the wizard with the setup info the backend answers', async () => {
  const info = {
    configured: true,
    rootPath: '/Applications/StackPort',
    defaultRoot: '/Applications/StackPort',
    setup: { ...config.setup, completed: false },
  };
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    return cmd === 'settings_rerun_setup' ? info : undefined;
  });
  useSetupStore.setState({ info: null });
  await useSettingsStore.getState().rerunSetup();
  expect(calls).toEqual([['settings_rerun_setup', {}]]);
  // The wizard is driven by the setup store, so the answer goes straight there instead of
  // waiting for the `settings:changed` round trip App.tsx also listens to.
  expect(useSetupStore.getState().info?.setup?.completed).toBe(false);
  expect(useSettingsStore.getState().saving).toBe(false);
});

// `applied` lives in the page's own state and dies with the mount; a `pending` panel that
// outlived it would come back on the next visit as the only half of a save that is long gone.
// A reload cannot be the thing that clears it — `settings_update` emits `settings:changed`
// before it answers, so that reload can land after the save whose result this is.
test('clearPending drops the last save half a reload must leave alone', async () => {
  mockIPC((cmd) => (cmd === 'settings_view' ? view : undefined));
  const pending = [{ kind: 'resolverRewrite' as const, reason: 'Yönetici izni verilmedi', cancelled: true }];
  useSettingsStore.setState({ pending });
  await useSettingsStore.getState().loadView();
  expect(useSettingsStore.getState().pending).toEqual(pending);
  useSettingsStore.getState().clearPending();
  expect(useSettingsStore.getState().pending).toEqual([]);
});
