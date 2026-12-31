import { mockIPC } from '@tauri-apps/api/mocks';
import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { MemoryRouter, useLocation } from 'react-router';
import { sitesView } from '../../features/dashboard/DashboardPage.fixtures';
import { useDirtyStore } from '../../stores/dirty';
import { useServicesStore } from '../../stores/services';
import { useSitesStore } from '../../stores/sites';
import { useToasts } from '../../stores/toasts';
import type { ServiceStatus } from '../../types';
import { CommandPalette } from './CommandPalette';
import { usePaletteShortcut } from './usePaletteShortcut';
import { stubConfirm } from '../../test/confirm';

const nginx = { id: 'nginx', name: 'Nginx 1.30.9', state: 'running', supportsReload: true } as ServiceStatus;

function Host({ dialog = false }: { dialog?: boolean }) {
  const [open, setOpen] = useState(false);
  usePaletteShortcut(setOpen);
  return (
    <>
      <button type="button">önceki odak</button>
      <p data-testid="location">{useLocation().pathname}</p>
      {dialog ? <div role="dialog" aria-label="başka" /> : null}
      {open ? <CommandPalette onClose={() => setOpen(false)} /> : null}
    </>
  );
}

function setup(handlers: Record<string, (args: never) => unknown> = {}, dialog = false) {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd in handlers) return handlers[cmd]?.(args as never);
    return cmd === 'sites_list' ? sitesView : undefined;
  });
  render(
    <MemoryRouter initialEntries={['/php']}>
      <Host dialog={dialog} />
    </MemoryRouter>,
  );
  return calls;
}

const openPalette = () => userEvent.keyboard('{Meta>}k{/Meta}');

beforeEach(() => {
  useDirtyStore.setState({ flags: {} });
  useSitesStore.setState({ view: null });
  useServicesStore.setState({ byId: { nginx }, order: ['nginx'], busy: {} });
  useToasts.setState({ toasts: [] });
});

test('⌘K opens it, typing narrows the list and Enter goes to the page', async () => {
  setup();
  await openPalette();
  const input = screen.getByRole('combobox', { name: 'Hızlı komut' });
  expect(input).toHaveFocus();
  await userEvent.type(input, 'loglar');
  expect(screen.getAllByRole('option')).toHaveLength(1);
  expect(screen.getByRole('option', { name: 'Loglar' })).toHaveAttribute('aria-selected', 'true');
  await userEvent.keyboard('{Enter}');
  await waitFor(() => expect(screen.getByTestId('location')).toHaveTextContent('/logs'));
  expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
});

test('the arrows walk the list and wrap around its ends', async () => {
  setup();
  await openPalette();
  await userEvent.type(screen.getByRole('combobox'), 'nginx 1');
  const [stop, restart] = screen.getAllByRole('option');
  expect(stop).toHaveAttribute('aria-selected', 'true');
  await userEvent.keyboard('{ArrowDown}');
  expect(restart).toHaveAttribute('aria-selected', 'true');
  expect(screen.getByRole('combobox')).toHaveAttribute('aria-activedescendant', restart?.id);
  await userEvent.keyboard('{ArrowDown}');
  expect(stop).toHaveAttribute('aria-selected', 'true');
  await userEvent.keyboard('{ArrowUp}');
  expect(restart).toHaveAttribute('aria-selected', 'true');
});

test('a service command runs and says so', async () => {
  const calls = setup({ services_stop: () => ({ ...nginx, state: 'stopped' }) });
  await openPalette();
  await userEvent.type(screen.getByRole('combobox'), 'nginx durdur{Enter}');
  await waitFor(() => expect(useToasts.getState().toasts).toHaveLength(1));
  expect(useToasts.getState().toasts[0]).toMatchObject({ tone: 'ok', title: 'Nginx 1.30.9 durduruldu' });
  expect(calls).toContainEqual(['services_stop', { id: 'nginx' }]);
});

test('a failing command is reported instead of being lost with the closed window', async () => {
  setup({ services_stop: () => Promise.reject({ kind: 'process', message: 'Nginx durmadı' }) });
  await openPalette();
  await userEvent.type(screen.getByRole('combobox'), 'nginx durdur{Enter}');
  await waitFor(() =>
    expect(useToasts.getState().toasts[0]).toMatchObject({ tone: 'danger', title: 'Nginx durmadı' }),
  );
});

test('a site opens in the browser', async () => {
  const calls = setup();
  await openPalette();
  await userEvent.type(screen.getByRole('combobox'), 'shop');
  await userEvent.click(await screen.findByRole('option', { name: /Shop sitesini aç/ }));
  expect(calls).toContainEqual(['system_open_url', { url: 'https://shop.test' }]);
});

test('an unsaved draft is asked about before the page changes', async () => {
  setup();
  useDirtyStore.getState().set('php-settings', true);
  const confirm = stubConfirm(false);
  await openPalette();
  await userEvent.type(screen.getByRole('combobox'), 'loglar{Enter}');
  expect(confirm).toHaveBeenCalledTimes(1);
  expect(screen.getByTestId('location')).toHaveTextContent('/php');
});

test('Escape closes it and gives the keyboard back', async () => {
  setup();
  const before = screen.getByRole('button', { name: 'önceki odak' });
  before.focus();
  await openPalette();
  await userEvent.keyboard('{Tab}');
  expect(screen.getByRole('combobox')).toHaveFocus();
  await userEvent.keyboard('{Escape}');
  expect(screen.queryByRole('combobox')).not.toBeInTheDocument();
  expect(before).toHaveFocus();
});

test('⌘K does nothing over an open dialog', async () => {
  setup({}, true);
  await openPalette();
  expect(screen.queryByRole('combobox')).not.toBeInTheDocument();
});

test('no match says what was looked for and Enter does nothing', async () => {
  setup();
  await openPalette();
  await userEvent.type(screen.getByRole('combobox'), 'zzz{Enter}');
  expect(screen.getByText('“zzz” için bir şey bulunamadı.')).toBeInTheDocument();
  expect(screen.getByRole('combobox')).toBeInTheDocument();
});
