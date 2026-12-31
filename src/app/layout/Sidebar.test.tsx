import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router';
import { useDirtyStore } from '../../stores/dirty';
import { useJobsStore } from '../../stores/jobs';
import { usePackagesStore } from '../../stores/packages';
import { catalogEntry } from '../../stores/packages.fixtures';
import { useServicesStore } from '../../stores/services';
import type { ServiceStatus } from '../../types';
import { Sidebar } from './Sidebar';
import { UNSAVED, stubConfirm } from '../../test/confirm';

function Probe() {
  return <p data-testid="location">{useLocation().pathname}</p>;
}

function renderSidebar() {
  return render(
    <MemoryRouter initialEntries={['/php']}>
      <Sidebar onToggleJobs={() => undefined} onOpenPalette={() => undefined} />
      <Routes>
        <Route path="*" element={<Probe />} />
      </Routes>
    </MemoryRouter>,
  );
}

beforeEach(() => {
  useDirtyStore.setState({ flags: {} });
  useServicesStore.setState({ byId: {}, order: [] });
  useJobsStore.setState({ jobs: {}, order: [] });
});

test('navigation is free when nothing is dirty', async () => {
  renderSidebar();
  await userEvent.click(screen.getByRole('link', { name: 'Loglar' }));
  expect(screen.getByTestId('location')).toHaveTextContent('/logs');
});

test('a dirty form asks before leaving and stays on "no"', async () => {
  useDirtyStore.getState().set('php-settings', true);
  const confirm = stubConfirm(false);
  renderSidebar();
  await userEvent.click(screen.getByRole('link', { name: 'Loglar' }));
  expect(confirm).toHaveBeenCalledWith(UNSAVED);
  expect(screen.getByTestId('location')).toHaveTextContent('/php');
  confirm.mockReturnValue(true);
  await userEvent.click(screen.getByRole('link', { name: 'Loglar' }));
  await waitFor(() => expect(screen.getByTestId('location')).toHaveTextContent('/logs'));
});

test('the link of the page you are already on never prompts', async () => {
  useDirtyStore.getState().set('php-settings', true);
  const confirm = stubConfirm(false);
  renderSidebar();
  await userEvent.click(screen.getByRole('link', { name: 'PHP' }));
  expect(confirm).not.toHaveBeenCalled();
  expect(screen.getByTestId('location')).toHaveTextContent('/php');
});

test('the Siteler item is between MySQL and DNS, and Ayarlar then Doctor close the list', () => {
  renderSidebar();
  const links = screen.getAllByRole('link').map((a) => a.textContent);
  expect(links).toEqual([
    'Panel',
    'Servisler',
    'PHP',
    'Nginx',
    'MySQL',
    'Siteler',
    'DNS',
    'SSL',
    'Loglar',
    'Ayarlar',
    'Doctor',
  ]);
});

test('the services link says how many updates and new series are waiting', () => {
  const update = (series: string) => ({ from: `${series}.1`, to: `${series}.2`, series });
  usePackagesStore.setState({
    catalog: [
      catalogEntry({ id: 'php', name: 'PHP', updates: [update('8.4'), update('8.3')] }),
      catalogEntry({ id: 'node', name: 'Node.js', newSeries: [{ series: '26', version: '26.15.1' }] }),
    ],
  });
  renderSidebar();
  expect(screen.getByRole('link', { name: 'Servisler 3 yeni sürüm var' })).toBeInTheDocument();
  usePackagesStore.setState({ catalog: [] });
});

const service = (id: string, state: ServiceStatus['state']): ServiceStatus => ({
  id, name: id, kind: 'x', version: null, state, pid: null, startedAt: null, message: null,
  error: null, autostart: false, endpoint: null, restarts: 0, supportsReload: false,
});

test('a service page says how its service is doing, in words as well as by sign', () => {
  useServicesStore.setState({
    byId: { nginx: service('nginx', 'failed'), 'php-8.4': service('php-8.4', 'running') },
    order: ['nginx', 'php-8.4'],
  });
  renderSidebar();
  expect(screen.getByRole('link', { name: 'Nginx Hata' })).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'PHP Çalışıyor' })).toBeInTheDocument();
  expect(screen.getByRole('link', { name: 'MySQL' })).toBeInTheDocument();
});

test('a running job shows how far it is without opening the list', () => {
  useJobsStore.setState({
    order: ['j'],
    jobs: {
      j: {
        id: 'j', kind: 'install', title: 'PHP 8.4.24 kuruluyor', status: 'running', progress: 0.25,
        message: null, error: null, startedAt: '', finishedAt: null, log: [],
      } as never,
    },
  });
  renderSidebar();
  expect(screen.getByRole('progressbar', { name: 'PHP 8.4.24 kuruluyor' })).toHaveAttribute('aria-valuenow', '25');
  expect(screen.getByRole('button', { name: 'İşler' })).toBeInTheDocument();
});
