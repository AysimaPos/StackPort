import { render } from '@testing-library/react';
import { mockIPC } from '@tauri-apps/api/mocks';
import { MemoryRouter } from 'react-router';
import { ToastHost } from '../../components/Toast/ToastHost';
import type { AppConfig, ServiceStatus, SettingsView } from '../../types';
import { SettingsPage } from './SettingsPage';

export const config: AppConfig = {
  version: 1,
  language: 'tr',
  theme: 'system',
  windowMode: 'maximized',
  startHidden: false,
  loginItem: false,
  ports: { http: 80, https: 443, mysql: 3306, dns: 35353 },
  tlds: ['test'],
  defaultPhp: '8.4',
  pathIntegration: true,
  services: {},
  mysql: { activeVersion: null, rootPassword: '' },
  restartPolicy: { enabled: true, maxRestarts: 5, windowSeconds: 60 },
  nginx: { workerProcesses: 2, clientMaxBodySize: '256m', phpMyAdminClientMaxBodySize: '256m', gzip: true, keepaliveTimeout: 65 },
  ssl: { firefoxEnterpriseEnabledByUs: false },
  setup: { completed: true, packages: 'done', dns: 'done', ssl: 'done', path: 'done', autostart: 'done' },
  seenSeries: null,
};

export const view: SettingsView = {
  config,
  rootPath: '/Applications/StackPort',
  wwwPath: '/Applications/StackPort/www',
  appVersion: '0.1.0',
  hasRootPassword: true,
  loginItem: { supported: true, enabled: false, reason: null },
  pathIntegration: [
    { path: '/Users/x/.zshrc', exists: true, state: { state: 'ok' } },
    { path: '/Users/x/.bash_profile', exists: true, state: { state: 'missing' } },
  ],
  phpSeries: ['8.4'],
  packages: [{ id: 'php', name: 'PHP', installed: ['8.4.24'], latest: '8.4.24' }],
  restartRequired: false,
};

export const nginx: ServiceStatus = {
  id: 'nginx',
  name: 'Nginx',
  kind: 'nginx',
  version: '1.29.2',
  state: 'running',
  pid: 42,
  startedAt: null,
  message: null,
  error: null,
  autostart: false,
  endpoint: '127.0.0.1:80',
  restarts: 0,
  supportsReload: true,
};

export type Handler = (args: unknown) => unknown;

export function mock(handlers: Record<string, Handler> = {}, current: SettingsView = view) {
  const calls: Array<[string, unknown]> = [];
  mockIPC(
    (cmd, args) => {
      calls.push([cmd, args]);
      if (cmd === 'settings_view') return current;
      if (cmd === 'services_list') return [nginx];
      return handlers[cmd]?.(args);
    },
    { shouldMockEvents: true },
  );
  return calls;
}

export const renderPage = () =>
  render(
    <MemoryRouter>
      <SettingsPage />
      <ToastHost />
    </MemoryRouter>,
  );
