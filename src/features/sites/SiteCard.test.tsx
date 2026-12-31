import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { makeSiteView } from '../../test/siteFixtures';
import type { SiteView } from '../../types';
import { SiteCard } from './SiteCard';

const shop: SiteView = makeSiteView();

function renderCard(props: Partial<Parameters<typeof SiteCard>[0]> = {}) {
  const onOpen = vi.fn();
  render(
    <SiteCard
      view={shop}
      busy={false}
      onOpen={onOpen}
      onReveal={() => undefined}
      onTerminal={() => undefined}
      onLogs={() => undefined}
      onDoctor={() => undefined}
      onEdit={() => undefined}
      onRemove={() => undefined}
      {...props}
    />,
  );
  return onOpen;
}

test('both the address and the open button open the site while nginx is running', async () => {
  const onOpen = renderCard({ nginxRunning: true });
  await userEvent.click(screen.getByRole('button', { name: 'https://shop.test' }));
  await userEvent.click(screen.getByRole('button', { name: 'Tarayıcıda aç' }));
  expect(onOpen).toHaveBeenCalledTimes(2);
});

test('the address follows the open button and is disabled while nginx is not running', async () => {
  const onOpen = renderCard({ nginxRunning: false });
  const url = screen.getByRole('button', { name: 'https://shop.test' });
  expect(url).toBeDisabled();
  expect(screen.getByRole('button', { name: 'Tarayıcıda aç' })).toBeDisabled();
  await userEvent.click(url);
  expect(onOpen).not.toHaveBeenCalled();
});

test('a healthy site wears only its own facts', () => {
  renderCard();
  expect(screen.getByText('Laravel')).toBeInTheDocument();
  expect(screen.getByText('PHP 8.4')).toBeInTheDocument();
  expect(screen.getByText('SSL')).toBeInTheDocument();
  expect(screen.getByText('HTTPS zorunlu')).toBeInTheDocument();
  expect(screen.getByText('Sertifika: 380 gün')).not.toHaveClass('warn');
  expect(screen.queryByText('Klasör bulunamadı')).not.toBeInTheDocument();
  expect(screen.queryByText('PHP 8.4 kurulu değil')).not.toBeInTheDocument();
});

test('a missing folder, an uninstalled series with a fallback and an expiring certificate each get a badge', () => {
  renderCard({
    view: {
      ...shop,
      folderExists: false,
      phpInstalled: false,
      phpEffective: '8.3',
      certDaysLeft: 12,
    },
  });
  expect(screen.getByText('Klasör bulunamadı')).toHaveClass('danger');
  expect(screen.getByText('PHP 8.4 kurulu değil')).toHaveClass('warn');
  expect(screen.getByText('8.3 ile çalışıyor')).toBeInTheDocument();
  expect(screen.getByText('Sertifika: 12 gün')).toHaveClass('warn');
});

// M3: a mutation in flight, or `sites.json` being unreadable, is signalled through `busy` — Logs
// and the doctor toggle need a fresh read of the list to resolve the site, so they go out of
// reach exactly like Edit and Remove already do.
test('logs and the doctor toggle are out of reach while busy, alongside edit and remove', () => {
  renderCard({ busy: true });
  expect(screen.getByRole('button', { name: 'Loglar' })).toBeDisabled();
  expect(screen.getByRole('button', { name: 'Doctor' })).toBeDisabled();
  expect(screen.getByRole('button', { name: 'Düzenle' })).toBeDisabled();
  expect(screen.getByRole('button', { name: 'Sil' })).toBeDisabled();
});

test('a static site without SSL says so instead of naming a series', () => {
  renderCard({
    view: {
      ...shop,
      site: { ...shop.site, kind: 'static', php: null, ssl: false, forceHttps: false },
      phpEffective: null,
      certDaysLeft: null,
    },
  });
  expect(screen.getByText('Statik')).toBeInTheDocument();
  expect(screen.queryByText(/PHP/)).not.toBeInTheDocument();
  expect(screen.getByText('SSL yok')).toBeInTheDocument();
  expect(screen.queryByText('HTTPS zorunlu')).not.toBeInTheDocument();
  expect(screen.queryByText(/Sertifika:/)).not.toBeInTheDocument();
});
