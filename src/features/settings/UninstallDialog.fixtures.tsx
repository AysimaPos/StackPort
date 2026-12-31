import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { ToastHost } from '../../components/Toast/ToastHost';
import { useJobsStore } from '../../stores/jobs';
import type { JobUpdate, StepResult, UninstallStep } from '../../types';
import { UninstallDialog } from './UninstallDialog';

export const steps: UninstallStep[] = [
  {
    id: 'stopServices',
    title: 'Servisleri durdur',
    detail: 'nginx, php-fpm, mysqld',
    needsAdmin: false,
    optional: false,
  },
  {
    id: 'removeResolvers',
    title: 'Çözümleyici dosyalarını sil',
    detail: '/etc/resolver/test',
    needsAdmin: true,
    optional: true,
  },
  {
    id: 'removeRoot',
    title: 'StackPort klasörünü sil',
    detail: '/Applications/StackPort (www korunur)',
    needsAdmin: false,
    optional: false,
  },
];

export const result = (over: Partial<StepResult> & Pick<StepResult, 'id'>): StepResult => ({
  title: steps.find((s) => s.id === over.id)?.title ?? 'Adım',
  status: 'done',
  message: 'Tamamlandı',
  ...over,
});

export const jobUpdate = (over: Partial<JobUpdate> = {}): JobUpdate => ({
  id: 'job-1',
  kind: 'uninstall',
  title: 'StackPort kaldırılıyor',
  status: 'succeeded',
  progress: null,
  message: null,
  error: null,
  line: null,
  ...over,
});

export /** `job:update` is subscribed once, app-wide, in `App`; these tests feed the store by hand. */
const endJob = (over: Partial<JobUpdate> = {}) => useJobsStore.getState().applyUpdate(jobUpdate(over));

export type Handler = (args: unknown) => unknown;

export function mock(handlers: Record<string, Handler> = {}) {
  const calls: Array<[string, unknown]> = [];
  mockIPC(
    (cmd, args) => {
      calls.push([cmd, args]);
      if (cmd === 'settings_uninstall_plan') return steps;
      return handlers[cmd]?.(args);
    },
    { shouldMockEvents: true },
  );
  return calls;
}

export const open = (onClose: () => void = () => undefined) =>
  render(
    <>
      <UninstallDialog open onClose={onClose} />
      <ToastHost />
    </>,
  );

export const start = async (calls: Array<[string, unknown]>) => {
  await screen.findByText('Servisleri durdur');
  await userEvent.click(screen.getByRole('button', { name: 'Kaldırmayı başlat' }));
  await waitFor(() => expect(calls.some(([cmd]) => cmd === 'settings_uninstall')).toBe(true));
};
