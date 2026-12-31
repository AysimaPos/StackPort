import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { ComponentProps } from 'react';
import { ToastHost } from '../../components/Toast/ToastHost';
import { useToasts } from '../../stores/toasts';
import type { AppConfig, SettingsView } from '../../types';
import { PortsCard } from './PortsCard';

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

const view: SettingsView = {
  config,
  rootPath: '/Applications/StackPort',
  wwwPath: '/Applications/StackPort/www',
  appVersion: '0.1.0',
  hasRootPassword: true,
  loginItem: { supported: true, enabled: false, reason: null },
  pathIntegration: [{ path: '/Users/x/.zshrc', exists: true, state: { state: 'ok' } }],
  phpSeries: ['8.4'],
  packages: [],
  restartRequired: false,
};

function renderCard(over: Partial<ComponentProps<typeof PortsCard>> = {}) {
  const props = {
    view,
    saving: false,
    onPreview: vi.fn().mockResolvedValue([]),
    onSave: vi.fn().mockResolvedValue(undefined),
    ...over,
  };
  render(
    <>
      <PortsCard {...props} />
      <ToastHost />
    </>,
  );
  return props;
}

beforeEach(() => useToasts.setState({ toasts: [] }));

const retype = async (label: string, value: string) => {
  const input = screen.getByLabelText(label);
  await userEvent.clear(input);
  await userEvent.type(input, value);
};

const save = () => userEvent.click(screen.getByRole('button', { name: 'Kaydet' }));

test('a local validation error is shown before any command runs', async () => {
  const props = renderCard();
  await retype('HTTP', '0');
  await save();
  expect(await screen.findByText('1 ile 65535 arasında bir port yaz')).toBeInTheDocument();
  expect(props.onPreview).not.toHaveBeenCalled();
  expect(props.onSave).not.toHaveBeenCalled();
});

test('a change with no consequences saves without a dialog', async () => {
  const props = renderCard();
  await retype('HTTP', '8080');
  await save();
  await waitFor(() => expect(props.onSave).toHaveBeenCalledTimes(1));
  expect(props.onPreview).toHaveBeenCalledWith({ ports: { http: 8080 } });
  expect(props.onSave).toHaveBeenCalledWith({ ports: { http: 8080 } });
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
});

test('a change with consequences shows them and saves only after confirmation', async () => {
  const props = renderCard({
    onPreview: vi.fn().mockResolvedValue([
      { kind: 'nginxRerender', detail: '80 → 8080', needsAdmin: false },
      { kind: 'resolverRewrite', detail: '/etc/resolver/test', needsAdmin: true },
    ]),
  });
  await retype('HTTP', '8080');
  await save();
  const dialog = await screen.findByRole('dialog');
  expect(within(dialog).getByText('Nginx ayarları yeniden üretilir ve yeniden yüklenir')).toBeInTheDocument();
  expect(within(dialog).getByText('/etc/resolver dosyaları yeniden yazılır')).toBeInTheDocument();
  expect(within(dialog).getByText('80 → 8080')).toBeInTheDocument();
  expect(within(dialog).getByText('Bu adım için macOS şifreni soracak.')).toBeInTheDocument();
  expect(props.onSave).not.toHaveBeenCalled();
  // Dismissing the dialog changes nothing.
  await userEvent.click(within(dialog).getByRole('button', { name: 'İptal' }));
  await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  expect(props.onSave).not.toHaveBeenCalled();
  await save();
  const again = await screen.findByRole('dialog');
  await userEvent.click(within(again).getByRole('button', { name: 'Kaydet ve uygula' }));
  await waitFor(() => expect(props.onSave).toHaveBeenCalledTimes(1));
  expect(props.onSave).toHaveBeenCalledWith({ ports: { http: 8080 } });
});

test("duplicate ports and a low DNS port are refused locally with the backend's wording", async () => {
  const props = renderCard();
  await retype('HTTPS', '80');
  await save();
  expect(await screen.findByText('Portlar birbirinden farklı olmalı')).toBeInTheDocument();
  expect(props.onPreview).not.toHaveBeenCalled();
  await retype('HTTPS', '443');
  await retype('DNS', '53');
  await save();
  expect(await screen.findByText("DNS portu 1024'ten küçük olamaz")).toBeInTheDocument();
  expect(props.onPreview).not.toHaveBeenCalled();
});

test('saving with nothing changed says so instead of doing nothing', async () => {
  const props = renderCard();
  await save();
  expect(await screen.findByText('Değişiklik yok')).toBeInTheDocument();
  expect(props.onPreview).not.toHaveBeenCalled();
  expect(props.onSave).not.toHaveBeenCalled();
});
