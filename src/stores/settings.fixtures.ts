import type { AppConfig, SettingsSaveResult, SettingsView } from '../types';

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
  // `settings_get` and every `SettingsView.config` are redacted: the root password is always "".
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
  pathIntegration: [{ path: '/Users/x/.zshrc', exists: true, state: { state: 'ok' } }],
  phpSeries: ['8.4'],
  packages: [{ id: 'php', name: 'PHP', installed: ['8.4.24'], latest: '8.4.24' }],
  restartRequired: false,
};

export const result = (
  next: SettingsView,
  pending: SettingsSaveResult['pending'] = [],
): SettingsSaveResult => ({
  view: next,
  consequences: [{ kind: 'nginxRerender', detail: '80 → 8080', needsAdmin: false }],
  applied: ['nginxRerender'],
  pending,
});
