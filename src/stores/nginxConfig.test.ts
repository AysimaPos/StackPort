import { mockIPC } from '@tauri-apps/api/mocks';
import { useNginxConfigStore } from './nginxConfig';
import type { NginxConfigView } from '../types';

const view: NginxConfigView = {
  settings: { workerProcesses: 2, clientMaxBodySize: '256m', phpMyAdminClientMaxBodySize: '256m', gzip: true, keepaliveTimeout: 65 },
  httpPort: 80,
  installed: true,
  running: true,
  customPath: '/root/config/nginx/custom/http.conf',
  customHttp: '# mine\n',
  generated: [{ name: 'nginx.conf', content: 'worker_processes 2;\n' }],
};

beforeEach(() => useNginxConfigStore.setState({ view: null, loading: false, saving: false }));

test('load fetches the view and saves replace it', async () => {
  mockIPC((cmd, args) => {
    if (cmd === 'nginx_get_config') return view;
    if (cmd === 'nginx_save_settings')
      return { view: { ...view, settings: (args as { settings: NginxConfigView['settings'] }).settings }, output: 'syntax is ok', reloaded: true, reloadError: null };
    if (cmd === 'nginx_save_custom_http') return { view: { ...view, customHttp: (args as { text: string }).text }, output: 'syntax is ok', reloaded: false, reloadError: { kind: 'notRunning', message: 'x' } };
    if (cmd === 'nginx_test_config') return 'syntax is ok';
    return undefined;
  });
  await useNginxConfigStore.getState().load();
  expect(useNginxConfigStore.getState().view?.httpPort).toBe(80);
  const saved = await useNginxConfigStore.getState().saveSettings({ ...view.settings, workerProcesses: 4 });
  expect(saved.reloaded).toBe(true);
  expect(useNginxConfigStore.getState().view?.settings.workerProcesses).toBe(4);
  const custom = await useNginxConfigStore.getState().saveCustomHttp('gzip off;\n');
  expect(custom.reloadError?.kind).toBe('notRunning');
  expect(useNginxConfigStore.getState().view?.customHttp).toBe('gzip off;\n');
  expect(await useNginxConfigStore.getState().test()).toBe('syntax is ok');
  expect(useNginxConfigStore.getState().saving).toBe(false);
});
