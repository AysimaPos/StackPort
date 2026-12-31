import { mockIPC } from '@tauri-apps/api/mocks';
import type { AppConfig, DnsView, ServiceStatus, SettingsView, SetupInfo, SslView } from '../../types';

export const dnsService: ServiceStatus = {
  id: 'dns',
  name: 'DNS',
  kind: 'dns',
  version: null,
  state: 'running',
  pid: 55,
  startedAt: null,
  message: null,
  error: null,
  autostart: true,
  endpoint: '127.0.0.1:35353',
  restarts: 0,
  supportsReload: false,
};

export const dnsView: DnsView = {
  service: dnsService,
  port: 35353,
  tlds: [{ tld: 'test', resolver: { state: 'missing' } }],
  resolverDir: '/Applications/StackPort/config/resolver',
  resolverContent: 'nameserver 127.0.0.1\nport 35353\n',
};

export const sslView: SslView = {
  ca: {
    subject: 'StackPort Local CA',
    notAfter: '2036-09-10T12:14:18+00:00',
    daysLeft: 3649,
    fingerprint: 'aabbcc',
    sans: [],
  },
  caPath: '/Applications/StackPort/ssl/ca/stackport-ca.pem',
  trusted: false,
  defaultCert: null,
  firefox: { installed: true, enterpriseEnabled: false, caInstalled: false },
  httpsPort: 443,
  httpsActive: false,
  siteCerts: [],
};

export const setupInfo: SetupInfo = {
  configured: true,
  rootPath: '/Applications/StackPort',
  defaultRoot: '/Applications/StackPort',
  language: 'tr',
  setup: {
    completed: false,
    packages: 'pending',
    dns: 'pending',
    ssl: 'pending',
    path: 'pending',
    autostart: 'pending',
  },
};

// Only what the PATH card reads out of the settings view; the rest of the config is inert here.
export const settingsConfig = {
  version: 1,
  language: 'tr',
  theme: 'system',
  windowMode: 'maximized',
  startHidden: false,
  loginItem: false,
  ports: { http: 80, https: 443, mysql: 3306, dns: 35353 },
  tlds: ['test'],
  defaultPhp: null,
  pathIntegration: false,
  services: {},
  mysql: { activeVersion: null, rootPassword: '' },
  restartPolicy: { enabled: true, maxRestarts: 5, windowSeconds: 60 },
  nginx: { workerProcesses: 2, clientMaxBodySize: '256m', phpMyAdminClientMaxBodySize: '256m', gzip: true, keepaliveTimeout: 65 },
  ssl: { firefoxEnterpriseEnabledByUs: false },
  setup: setupInfo.setup!,
  seenSeries: null,
} satisfies AppConfig;

export const settingsView: SettingsView = {
  config: settingsConfig,
  rootPath: '/Applications/StackPort',
  wwwPath: '/Applications/StackPort/www',
  appVersion: '0.1.0',
  hasRootPassword: false,
  loginItem: { supported: true, enabled: false, reason: null },
  pathIntegration: [{ path: '/Users/x/.zshrc', exists: true, state: { state: 'missing' } }],
  phpSeries: [],
  packages: [],
  restartRequired: false,
};

export type Handler = (args: unknown) => unknown;

export function mock(handlers: Record<string, Handler>, dns: DnsView = dnsView, ssl: SslView = sslView) {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'dns_status') return dns;
    if (cmd === 'ssl_status') return ssl;
    if (cmd === 'settings_view') return settingsView;
    return handlers[cmd]?.(args);
  });
  return calls;
}
