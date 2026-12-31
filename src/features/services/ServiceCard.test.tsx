import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ServiceCard } from './ServiceCard';
import type { ServiceStatus } from '../../types';

const base: ServiceStatus = {
  id: 'nginx',
  name: 'Nginx 1.30.5',
  kind: 'nginx',
  version: '1.30.5',
  state: 'stopped',
  pid: null,
  startedAt: null,
  message: null,
  error: null,
  autostart: true,
  endpoint: 'http://localhost',
  restarts: 0,
  supportsReload: true,
};

test('stopped service offers start; running service offers stop/restart/reload', async () => {
  const handlers = {
    onStart: vi.fn(),
    onStop: vi.fn(),
    onRestart: vi.fn(),
    onReload: vi.fn(),
    onAutostart: vi.fn(),
  };
  const { rerender } = render(<ServiceCard service={base} busy={false} {...handlers} />);
  expect(screen.getByText('Durdu')).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Başlat' }));
  expect(handlers.onStart).toHaveBeenCalledWith('nginx');
  expect(screen.queryByRole('button', { name: 'Durdur' })).toBeNull();
  rerender(<ServiceCard service={{ ...base, state: 'running', pid: 4242 }} busy={false} {...handlers} />);
  expect(screen.getByText('Çalışıyor')).toBeInTheDocument();
  expect(screen.getByText('4242')).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Yeniden yükle' }));
  expect(handlers.onReload).toHaveBeenCalledWith('nginx');
  await userEvent.click(screen.getByRole('checkbox', { name: 'StackPort açılınca başlat' }));
  expect(handlers.onAutostart).toHaveBeenCalledWith('nginx', false);
});

test('failed service shows the error details', () => {
  const failed: ServiceStatus = {
    ...base,
    state: 'failed',
    message: 'Nginx başlatılamadı (çıkış kodu 1)',
    error: {
      kind: 'processFailed',
      message: 'Nginx başlatılamadı (çıkış kodu 1)',
      details: 'nginx: [emerg] bind() to 0.0.0.0:80 failed',
    },
  };
  render(
    <ServiceCard
      service={failed}
      busy={false}
      onStart={vi.fn()}
      onStop={vi.fn()}
      onRestart={vi.fn()}
      onReload={vi.fn()}
      onAutostart={vi.fn()}
    />,
  );
  expect(screen.getByText('Hata')).toBeInTheDocument();
  expect(screen.getByText(/bind\(\) to 0.0.0.0:80 failed/)).toBeInTheDocument();
});

test('a service that cannot reload never shows the Reload button', async () => {
  const handlers = {
    onStart: vi.fn(),
    onStop: vi.fn(),
    onRestart: vi.fn(),
    onReload: vi.fn(),
    onAutostart: vi.fn(),
  };
  render(
    <ServiceCard service={{ ...base, state: 'running', supportsReload: false }} busy={false} {...handlers} />,
  );
  expect(screen.getByRole('button', { name: 'Durdur' })).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Yeniden yükle' })).not.toBeInTheDocument();
});

const handlers = () => ({
  onStart: vi.fn(),
  onStop: vi.fn(),
  onRestart: vi.fn(),
  onReload: vi.fn(),
  onAutostart: vi.fn(),
});

test('a stopping service shows a busy stop button and no start button', () => {
  render(<ServiceCard service={{ ...base, state: 'stopping', pid: 4242 }} busy={false} {...handlers()} />);
  // A disabled "Başlat" under a service that is clearly shutting down reads as a bug: while it
  // stops, the card keeps the stop-side buttons and says what is happening.
  const stop = screen.getByRole('button', { name: 'Durduruluyor…' });
  expect(stop).toHaveAttribute('aria-busy', 'true');
  expect(stop).toBeDisabled();
  expect(screen.queryByRole('button', { name: 'Başlat' })).toBeNull();
  expect(screen.queryByRole('button', { name: 'Başlatılıyor…' })).toBeNull();
});

test('a starting service shows a busy start button', () => {
  render(<ServiceCard service={{ ...base, state: 'starting' }} busy={false} {...handlers()} />);
  const start = screen.getByRole('button', { name: 'Başlatılıyor…' });
  expect(start).toHaveAttribute('aria-busy', 'true');
  expect(start).toBeDisabled();
  expect(screen.queryByRole('button', { name: 'Durdur' })).toBeNull();
});

test('a failed service shows its details without a toggle button', () => {
  const failed: ServiceStatus = {
    ...base,
    state: 'failed',
    message: 'Nginx başlatılamadı (çıkış kodu 1)',
    error: {
      kind: 'processFailed',
      message: 'Nginx başlatılamadı (çıkış kodu 1)',
      details: 'nginx: [emerg] bind() to 0.0.0.0:80 failed',
    },
  };
  render(<ServiceCard service={failed} busy={false} {...handlers()} />);
  // The details are already open, so the toggle does nothing — it is not rendered at all.
  expect(screen.queryByRole('button', { name: 'Ayrıntılar' })).toBeNull();
  expect(screen.getByText(/bind\(\) to 0.0.0.0:80 failed/)).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'Başlat' })).toBeEnabled();
});

test('a service still running the previous version says that a restart switches to the new one', () => {
  render(
    <ServiceCard
      service={{ ...base, state: 'running', pid: 42, pendingVersion: '1.30.9' }}
      busy={false}
      {...handlers()}
    />,
  );
  expect(screen.getByRole('heading', { name: 'Nginx 1.30.5' })).toBeInTheDocument();
  expect(screen.getByText('1.30.9 kuruldu; geçmek için yeniden başlat.')).toBeInTheDocument();
});
