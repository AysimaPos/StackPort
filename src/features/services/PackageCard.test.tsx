import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { catalogVersion } from '../../stores/packages.fixtures';
import { PackageCard } from './PackageCard';

const entry = {
  id: 'php',
  name: 'PHP',
  kind: 'runtime' as const,
  updates: [],
  newSeries: [],
  versions: [
    catalogVersion({ version: '8.4.24', series: '8.4', isDefault: true, lts: false, installed: true, path: '/x' }),
    catalogVersion({ version: '8.3.33', series: '8.3', isDefault: false, lts: false, installed: false, path: null }),
  ],
};

test('shows install for missing versions and uninstall for installed ones', async () => {
  const onInstall = vi.fn();
  const onUninstall = vi.fn();
  render(<PackageCard entry={entry} onInstall={onInstall} onUpdate={vi.fn()} onUninstall={onUninstall} />);
  await userEvent.click(screen.getByRole('button', { name: 'Kur' }));
  expect(onInstall).toHaveBeenCalledWith('8.3.33');
  await userEvent.click(screen.getByRole('button', { name: 'Kaldır' }));
  await userEvent.click(screen.getByRole('button', { name: 'Onayla' }));
  expect(onUninstall).toHaveBeenCalledWith('8.4.24', false);
  expect(screen.getByText('Varsayılan')).toBeInTheDocument();
  expect(screen.getByText('Kurulu')).toBeInTheDocument();
});

test('uses the mysql-specific purge label for the mysql package', async () => {
  const mysqlEntry = {
    id: 'mysql',
    name: 'MySQL',
    kind: 'runtime' as const,
    updates: [],
    newSeries: [],
    versions: [catalogVersion({ version: '8.4.11', series: '8.4', isDefault: true, lts: false, installed: true, path: '/x' })],
  };
  render(<PackageCard entry={mysqlEntry} onInstall={vi.fn()} onUpdate={vi.fn()} onUninstall={vi.fn()} />);
  await userEvent.click(screen.getByRole('button', { name: 'Kaldır' }));
  expect(screen.getByText('Veritabanı verilerini, ayar ve log dosyalarını da sil')).toBeInTheDocument();
  expect(screen.queryByText('Ayar ve log dosyalarını da sil')).not.toBeInTheDocument();
});

test('a version that updates an installed one is updated, not installed', async () => {
  const onInstall = vi.fn();
  const onUpdate = vi.fn();
  render(
    <PackageCard
      entry={{ ...entry, updates: [{ from: '8.3.32', to: '8.3.33', series: '8.3' }] }}
      onInstall={onInstall}
      onUpdate={onUpdate}
      onUninstall={vi.fn()}
    />,
  );
  expect(screen.getByText('Güncelleme var')).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Güncelle' }));
  expect(onUpdate).toHaveBeenCalledWith('8.3.33');
  expect(onInstall).not.toHaveBeenCalled();
});

test('nothing of a package is removed while one of its versions is being installed', () => {
  const both = { ...entry, versions: entry.versions.map((v, i) => ({ ...v, installed: i === 0 })) };
  render(
    <PackageCard entry={both} working="8.3.33" onInstall={vi.fn()} onUpdate={vi.fn()} onUninstall={vi.fn()} />,
  );
  expect(screen.getByRole('button', { name: 'Kaldır' })).toBeDisabled();
});

test('a replaced version is marked as old and says that the settings stay', async () => {
  const onUninstall = vi.fn();
  const versions = [
    catalogVersion({ version: '8.4.29', series: '8.4', installed: true, sharesData: true }),
    catalogVersion({ version: '8.4.28', series: '8.4', installed: true, sharesData: true, replacedBy: '8.4.29' }),
  ];
  render(
    <PackageCard entry={{ ...entry, versions }} onInstall={vi.fn()} onUpdate={vi.fn()} onUninstall={onUninstall} />,
  );
  expect(screen.getAllByText('Eski sürüm')).toHaveLength(1);
  await userEvent.click(screen.getAllByRole('button', { name: 'Kaldır' })[1]!);
  expect(screen.queryByRole('checkbox')).not.toBeInTheDocument();
  expect(screen.getByText('Ayarlar ve veriler kalan sürüm için saklanır.')).toBeInTheDocument();
  await userEvent.click(screen.getByRole('button', { name: 'Onayla' }));
  expect(onUninstall).toHaveBeenCalledWith('8.4.28', false);
});

// A tick made for one version must not decide about the next one.
test('the choice to delete settings is made anew for every version', async () => {
  const onUninstall = vi.fn();
  const versions = ['8.4.28', '8.3.37'].map((version) => catalogVersion({ version, installed: true }));
  render(
    <PackageCard entry={{ ...entry, versions }} onInstall={vi.fn()} onUpdate={vi.fn()} onUninstall={onUninstall} />,
  );
  const [first, second] = screen.getAllByRole('button', { name: 'Kaldır' });
  await userEvent.click(first!);
  await userEvent.click(screen.getByRole('checkbox'));
  await userEvent.click(screen.getByRole('button', { name: 'İptal' }));
  await userEvent.click(second!);
  expect(screen.getByRole('checkbox')).not.toBeChecked();
});

test('a version that would not be used is explained and not offered', () => {
  const versions = [
    catalogVersion({ version: '26.15.1', installed: true }),
    catalogVersion({ version: '24.24.0', replacedBy: '26.15.1' }),
  ];
  render(<PackageCard entry={{ ...entry, versions }} onInstall={vi.fn()} onUpdate={vi.fn()} onUninstall={vi.fn()} />);
  expect(screen.queryByRole('button', { name: 'Kur' })).not.toBeInTheDocument();
  expect(screen.getByText('26.15.1 kuruluyken kullanılmaz')).toBeInTheDocument();
});

// They live in the version's own folder, so nothing of them is kept and nothing is a choice.
test('removing a Node.js version says that its global npm packages go with it', async () => {
  const versions = [
    catalogVersion({ version: '26.15.1', installed: true, sharesData: true }),
    catalogVersion({ version: '24.24.0', installed: true, sharesData: true, replacedBy: '26.15.1' }),
  ];
  const view = (shown: typeof versions) => (
    <PackageCard
      entry={{ ...entry, id: 'node', name: 'Node.js', versions: shown }}
      onInstall={vi.fn()}
      onUpdate={vi.fn()}
      onUninstall={vi.fn()}
    />
  );
  const warning = 'npm install -g ile bu sürüme kurduğun paketler de silinir.';
  const { rerender } = render(view(versions));
  await userEvent.click(screen.getAllByRole('button', { name: 'Kaldır' })[1]!);
  expect(screen.getByText(warning)).toBeInTheDocument();
  expect(screen.queryByText('Ayarlar ve veriler kalan sürüm için saklanır.')).not.toBeInTheDocument();

  rerender(view([catalogVersion({ version: '24.24.0', installed: true })]));
  expect(screen.getByText(warning)).toBeInTheDocument();
  expect(screen.queryByRole('checkbox')).not.toBeInTheDocument();
});

test('a package is named once, by its header, and its versions are a list under that name', () => {
  render(<PackageCard entry={entry} onInstall={vi.fn()} onUpdate={vi.fn()} onUninstall={vi.fn()} />);
  const card = screen.getByRole('region', { name: 'PHP' });
  expect(within(card).getByRole('heading', { level: 3, name: 'PHP' })).toBeInTheDocument();
  expect(within(card).getByText('Servis')).toBeInTheDocument();
  const rows = within(within(card).getByRole('list', { name: 'Sürümler' })).getAllByRole('listitem');
  expect(rows).toHaveLength(2);
  expect(within(rows[0]!).getByText('8.4.24')).toBeInTheDocument();
  expect(within(rows[0]!).getByText('Kurulu')).toBeInTheDocument();
});

// The question opens under its own row, so nothing in the row jumps and the focus stays put.
test('the uninstall question belongs to the row it was asked in', async () => {
  const versions = ['8.4.28', '8.3.37'].map((version) => catalogVersion({ version, installed: true }));
  render(<PackageCard entry={{ ...entry, versions }} onInstall={vi.fn()} onUpdate={vi.fn()} onUninstall={vi.fn()} />);
  const rows = screen.getAllByRole('listitem');
  const ask = within(rows[1]!).getByRole('button', { name: 'Kaldır' });
  expect(ask).toHaveAttribute('aria-expanded', 'false');
  await userEvent.click(ask);
  expect(ask).toHaveAttribute('aria-expanded', 'true');
  expect(ask).toHaveFocus();
  expect(within(rows[1]!).getByRole('button', { name: 'Onayla' })).toBeInTheDocument();
  expect(within(rows[0]!).queryByRole('button', { name: 'Onayla' })).not.toBeInTheDocument();
  await userEvent.click(ask);
  expect(screen.queryByRole('button', { name: 'Onayla' })).not.toBeInTheDocument();
});
