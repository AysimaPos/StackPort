import { render, screen } from '@testing-library/react';
import type { AppConfig, PathFileStatus, SettingsView } from '../../types';
import { PathCard } from './PathCard';

const config: AppConfig = {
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

const viewWith = (pathIntegration: PathFileStatus[]): SettingsView => ({
  config,
  rootPath: '/Applications/StackPort',
  wwwPath: '/Applications/StackPort/www',
  appVersion: '0.1.0',
  hasRootPassword: true,
  loginItem: { supported: true, enabled: false, reason: null },
  pathIntegration,
  phpSeries: ['8.4'],
  packages: [],
  restartRequired: false,
});

test('a startup file that is a dangling symlink is named, and no toggle is offered', () => {
  render(
    <PathCard
      view={viewWith([
        { path: '/Users/x/.zshrc', exists: true, state: { state: 'brokenLink' } },
        { path: '/Users/x/.bash_profile', exists: true, state: { state: 'missing' } },
      ])}
      saving={false}
      onToggle={vi.fn()}
    />,
  );

  // `shell::path::write_target` refuses to replace a broken link with a regular file, so an
  // "enable" over this would fail every single time it was offered.
  expect(screen.getByText('Kırık bağlantı')).toBeInTheDocument();
  expect(
    screen.getByText(
      'Başlangıç dosyası, hedefi olmayan bir sembolik bağlantı. StackPort bu dosyaya yazamaz: bağlantıyı elle düzelt ya da sil, sonra tekrar dene.',
    ),
  ).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: "PATH'e ekle" })).toBeNull();
  expect(screen.queryByRole('button', { name: "PATH'ten çıkar" })).toBeNull();
});

test('without a broken link the toggle is still offered', () => {
  render(
    <PathCard
      view={viewWith([{ path: '/Users/x/.zshrc', exists: true, state: { state: 'missing' } }])}
      saving={false}
      onToggle={vi.fn()}
    />,
  );

  expect(screen.getByRole('button', { name: "PATH'e ekle" })).toBeEnabled();
  expect(screen.queryByText('Kırık bağlantı')).toBeNull();
});

test('a broken link hides the enable button but still lets PATH be switched off', () => {
  render(
    <PathCard
      view={viewWith([
        { path: '/Users/x/.zshrc', exists: true, state: { state: 'ok' } },
        { path: '/Users/x/.bash_profile', exists: true, state: { state: 'brokenLink' } },
      ])}
      saving={false}
      onToggle={vi.fn()}
    />,
  );

  // `disable` skips the dangling file (`read_or_empty` sees no file, `remove_block('')` changes
  // nothing) and rewrites the healthy one, so it succeeds — only `enable` is impossible.
  expect(screen.getByRole('button', { name: "PATH'ten çıkar" })).toBeEnabled();
  expect(screen.getByText('Kırık bağlantı')).toBeInTheDocument();
});
