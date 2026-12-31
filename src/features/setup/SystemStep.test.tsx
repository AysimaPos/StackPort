import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useDnsStore } from '../../stores/dns';
import { usePackagesStore } from '../../stores/packages';
import { useSettingsStore } from '../../stores/settings';
import { useSetupStore } from '../../stores/setup';
import { useSslStore } from '../../stores/ssl';
import { useToasts } from '../../stores/toasts';
import { SetupWizard } from './SetupWizard';
import { SystemStep } from './SystemStep';
import { mock, setupInfo } from './SystemStep.fixtures';

beforeEach(() => {
  useDnsStore.setState({ view: null, loading: false, saving: false, test: null });
  useSslStore.setState({ view: null, loading: false, saving: false });
  useSetupStore.setState({ info: setupInfo });
  useSettingsStore.setState({
    config: null,
    view: null,
    saving: false,
    pending: [],
    uninstallResults: [],
  });
  useToasts.setState({ toasts: [] });
});

test('renders both cards with their primary actions and the exact resolver file content', async () => {
  mock({});
  render(<SystemStep onNext={vi.fn()} />);
  expect(await screen.findByRole('button', { name: 'Çözümleyiciyi kur' })).toBeInTheDocument();
  expect(screen.getByText(/nameserver 127\.0\.0\.1/)).toBeInTheDocument();
  expect(screen.getByRole('button', { name: "CA'yı oluştur ve güven" })).toBeInTheDocument();
});

test('Devam skips only the steps still pending and always advances', async () => {
  useSetupStore.setState({
    info: { ...setupInfo, setup: { ...setupInfo.setup!, dns: 'done', ssl: 'pending', path: 'done' } },
  });
  const calls = mock({ setup_skip_step: () => setupInfo });
  const onNext = vi.fn();
  render(<SystemStep onNext={onNext} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Devam' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'setup_skip_step')).toBe(true));
  const skipCalls = calls.filter(([c]) => c === 'setup_skip_step');
  expect(skipCalls).toEqual([['setup_skip_step', { step: 'ssl' }]]);
  expect(onNext).toHaveBeenCalledTimes(1);
});

// The PATH integration card lives on this step too, so its step is skipped by the same button.
test('Devam skips the PATH step as well when it is still pending', async () => {
  useSetupStore.setState({
    info: { ...setupInfo, setup: { ...setupInfo.setup!, dns: 'done', ssl: 'done', path: 'pending' } },
  });
  const calls = mock({ setup_skip_step: () => setupInfo });
  const onNext = vi.fn();
  render(<SystemStep onNext={onNext} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Devam' }));
  await waitFor(() => expect(calls.some(([c]) => c === 'setup_skip_step')).toBe(true));
  expect(calls.filter(([c]) => c === 'setup_skip_step')).toEqual([['setup_skip_step', { step: 'path' }]]);
  expect(onNext).toHaveBeenCalledTimes(1);
});

test('Devam calls nothing but still advances once every step is already resolved', async () => {
  useSetupStore.setState({
    info: { ...setupInfo, setup: { ...setupInfo.setup!, dns: 'done', ssl: 'skipped', path: 'done' } },
  });
  const calls = mock({});
  const onNext = vi.fn();
  render(<SystemStep onNext={onNext} />);
  await userEvent.click(await screen.findByRole('button', { name: 'Devam' }));
  expect(onNext).toHaveBeenCalledTimes(1);
  expect(calls.some(([c]) => c === 'setup_skip_step')).toBe(false);
});

test('the wizard shows its steps in order and lands on system when DNS or SSL setup is pending', async () => {
  const calls = mock({});
  useSetupStore.setState({ info: setupInfo });
  render(<SetupWizard />);
  const steps = within(screen.getByRole('list', { name: 'StackPort kurulumu' })).getAllByRole('listitem');
  expect(steps.map((li) => li.textContent)).toEqual([
    'Kök klasör',
    'Sistem hazırlığı',
    'Servisleri kur',
    'Açılış ayarları',
    'Hazır',
  ]);
  expect(steps.map((li) => li.getAttribute('aria-current'))).toEqual([null, 'step', null, null, null]);
  expect(await screen.findByRole('button', { name: 'Çözümleyiciyi kur' })).toBeInTheDocument();
  expect(calls.some(([c]) => c === 'dns_status')).toBe(true);
});

test('the wizard starts at packages when every optional step is already resolved', async () => {
  usePackagesStore.setState({ catalog: [], loading: false });
  mock({ packages_catalog: () => [] });
  useSetupStore.setState({
    info: {
      ...setupInfo,
      setup: { ...setupInfo.setup!, dns: 'done', ssl: 'skipped', path: 'done', autostart: 'done' },
    },
  });
  render(<SetupWizard />);
  expect(
    await screen.findByText(
      'Başlamak için önerilen paketler seçili; her paket için sürümü değiştirebilirsin. İstediğin zaman Servisler ekranından ekleyip kaldırabilirsin.',
    ),
  ).toBeInTheDocument();
});

// "Sistem kurulumunu yeniden çalıştır" only flips `setup.completed`, so `initialStep` falls
// through to `packages` — and the DNS and certificate cards its own copy promises are behind the
// step the wizard just skipped past. Without a way back they stay out of reach for that run.
test('a rerun setup can walk back to the dns step', async () => {
  usePackagesStore.setState({ catalog: [], loading: false });
  mock({ packages_catalog: () => [] });
  useSetupStore.setState({
    info: {
      ...setupInfo,
      setup: { ...setupInfo.setup!, dns: 'done', ssl: 'skipped', path: 'done', autostart: 'done' },
    },
  });
  render(<SetupWizard />);
  expect(
    await screen.findByText(
      'Başlamak için önerilen paketler seçili; her paket için sürümü değiştirebilirsin. İstediğin zaman Servisler ekranından ekleyip kaldırabilirsin.',
    ),
  ).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Geri' }));
  expect(await screen.findByRole('button', { name: 'Çözümleyiciyi kur' })).toBeInTheDocument();
  expect(screen.getByText(/nameserver 127\.0\.0\.1/)).toBeInTheDocument();
});
