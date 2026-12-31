import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { ipc } from '../../lib/ipc';
import { useSitesStore } from '../../stores/sites';
import { makeSitesView, makeSiteView } from '../../test/siteFixtures';
import type { Detection, SitesView, SiteView } from '../../types';
import { SiteFormCard } from './SiteFormCard';

const shop: SiteView = makeSiteView();

const view: SitesView = makeSitesView({ sites: [shop] });

const detection: Detection = {
  path: '/projects/AcmeStore',
  kind: 'laravel',
  publicPath: 'public',
  suggestedName: 'AcmeStore',
  suggestedDomain: 'acmestore.test',
  phpConstraint: '^8.2',
  suggestedPhp: '8.4',
  hasEnv: true,
  hasEnvExample: true,
  hasVendor: true,
};

function setup(
  opts: {
    view?: SitesView;
    detect?: Detection;
    initial?: SiteView | null;
    pick?: string;
    blocked?: boolean;
  } = {},
) {
  const initial = opts.initial ?? null;
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'sites_pick_folder') return opts.pick ?? '/projects/AcmeStore';
    if (cmd === 'sites_detect') return opts.detect ?? detection;
    return undefined;
  });
  render(
    <SiteFormCard
      view={opts.view ?? view}
      initial={initial}
      saving={false}
      blocked={opts.blocked ?? false}
      onSubmit={async (form) => {
        if (initial) await ipc.sitesUpdate(initial.site.id, form);
        else await ipc.sitesAdd(form);
      }}
      onCancel={() => undefined}
    />,
  );
  return calls;
}

/** Runs the real "choose a folder" flow so the form holds a valid, detected draft. */
async function chooseFolder() {
  await userEvent.click(screen.getByRole('button', { name: 'Klasör seç…' }));
  await waitFor(() => expect(screen.getByLabelText('Alan adı')).toHaveValue('acmestore.test'));
}

const save = () => screen.getByRole('button', { name: 'Kaydet' });
const addedForm = (calls: Array<[string, unknown]>) => calls.find(([c]) => c === 'sites_add')?.[1];

beforeEach(() => {
  useSitesStore.setState({ view: null, loading: false, saving: false, reports: {} });
});

test('choosing a folder runs detection and prefills the form', async () => {
  const calls = setup();
  await chooseFolder();
  expect(calls.find(([c]) => c === 'sites_detect')?.[1]).toEqual({ path: '/projects/AcmeStore' });
  expect(screen.getByLabelText('Site adı')).toHaveValue('AcmeStore');
  expect(screen.getByLabelText('Alan adı')).toHaveValue('acmestore.test');
  expect(screen.getByLabelText('Public klasörü')).toHaveValue('public');
  expect(screen.getByText('Laravel projesi algılandı.')).toBeInTheDocument();
});

test('an invalid domain blocks saving with the domain message', async () => {
  setup();
  await chooseFolder();
  expect(save()).toBeEnabled();
  const domain = screen.getByLabelText('Alan adı');
  for (const bad of ['shop.dev', 'SHOP..test', 'shop']) {
    await userEvent.clear(domain);
    await userEvent.type(domain, bad);
    expect(
      screen.getByText('Küçük harf, rakam ve tire kullan; kayıtlı bir uzantıyla bitmeli'),
    ).toBeInTheDocument();
    expect(save()).toBeDisabled();
  }
});

test('a domain another site already uses shows domainTaken', async () => {
  setup();
  await chooseFolder();
  const domain = screen.getByLabelText('Alan adı');
  await userEvent.clear(domain);
  await userEvent.type(domain, 'shop.test');
  expect(screen.getByText('Bu alan adı zaten kullanılıyor')).toBeInTheDocument();
  expect(save()).toBeDisabled();
});

test('an invalid public path and an invalid body size each block saving', async () => {
  setup();
  await chooseFolder();
  const publicPath = screen.getByLabelText('Public klasörü');
  await userEvent.clear(publicPath);
  await userEvent.type(publicPath, '../public');
  expect(screen.getByText('Göreli bir yol yaz; .. kullanma')).toBeInTheDocument();
  expect(save()).toBeDisabled();
  await userEvent.clear(publicPath);
  await userEvent.type(publicPath, 'public');
  expect(save()).toBeEnabled();

  const size = screen.getByLabelText('Yükleme boyutu');
  await userEvent.clear(size);
  await userEvent.type(size, '256mb');
  expect(screen.getByText('Geçersiz boyut')).toBeInTheDocument();
  expect(save()).toBeDisabled();
});

test('turning SSL off disables the force-https checkbox and submits forceHttps false', async () => {
  const calls = setup();
  await chooseFolder();
  const force = screen.getByLabelText("HTTP'yi HTTPS'e yönlendir");
  expect(force).toBeEnabled();
  await userEvent.click(screen.getByLabelText('HTTPS sertifikası üret'));
  expect(force).toBeDisabled();
  await userEvent.click(save());
  await waitFor(() => expect(calls.some(([c]) => c === 'sites_add')).toBe(true));
  expect(addedForm(calls)).toMatchObject({ form: { ssl: false, forceHttps: false } });
});

test('a static site submits php: null and hides the PHP select', async () => {
  const calls = setup();
  await chooseFolder();
  expect(screen.getByLabelText('PHP sürümü')).toBeInTheDocument();
  await userEvent.selectOptions(screen.getByLabelText('Algılanan tür'), 'static');
  expect(screen.queryByLabelText('PHP sürümü')).not.toBeInTheDocument();
  await userEvent.click(save());
  await waitFor(() => expect(calls.some(([c]) => c === 'sites_add')).toBe(true));
  expect(addedForm(calls)).toMatchObject({ form: { kind: 'static', php: null } });
});

test('saving posts the normalised form', async () => {
  const calls = setup();
  await chooseFolder();
  await userEvent.type(screen.getByLabelText("Alias'lar"), ' WWW.AcmeStore.test. ');
  await userEvent.click(save());
  await waitFor(() => expect(calls.some(([c]) => c === 'sites_add')).toBe(true));
  expect(addedForm(calls)).toEqual({
    form: {
      name: 'AcmeStore',
      domain: 'acmestore.test',
      aliases: ['www.acmestore.test'],
      path: '/projects/AcmeStore',
      publicPath: 'public',
      kind: 'laravel',
      php: '8.4',
      ssl: true,
      forceHttps: true,
      maxBodySize: '256m',
    },
  });
});

test('with no PHP installed only a static site can be saved and sites.noPhp is shown', async () => {
  setup({ view: { ...view, phpSeries: [], defaultPhp: null } });
  await chooseFolder();
  expect(
    screen.getByText('Kurulu PHP yok. Statik site ekleyebilir ya da Servisler ekranından PHP kurabilirsin.'),
  ).toBeInTheDocument();
  expect(save()).toBeDisabled();
  await userEvent.selectOptions(screen.getByLabelText('Algılanan tür'), 'static');
  expect(save()).toBeEnabled();
});

test('a composer.json constraint newer than the selected series shows the constraint hint', async () => {
  setup({ detect: { ...detection, phpConstraint: '>=8.5', suggestedPhp: '8.4' } });
  await chooseFolder();
  expect(screen.getByText('composer.json en az PHP 8.5 istiyor.')).toBeInTheDocument();
});

test('re-pointing an existing site keeps its name and domain and takes the detected folder facts', async () => {
  const other: Detection = {
    path: '/projects/Other',
    kind: 'php',
    publicPath: 'web',
    suggestedName: 'Other',
    suggestedDomain: 'other.test',
    phpConstraint: null,
    suggestedPhp: '8.3',
    hasEnv: false,
    hasEnvExample: false,
    hasVendor: false,
  };
  const calls = setup({ initial: shop, detect: other, pick: '/projects/Other' });
  await userEvent.click(screen.getByRole('button', { name: 'Klasör seç…' }));
  await waitFor(() => expect(screen.getByLabelText('Proje klasörü')).toHaveValue('/projects/Other'));
  // The folder's own facts move; the site's identity does not — a re-point must never rename a
  // live site, which would move its certificate and rewrite its vhost's server_name.
  expect(screen.getByLabelText('Site adı')).toHaveValue('Shop');
  expect(screen.getByLabelText('Alan adı')).toHaveValue('shop.test');
  expect(screen.getByLabelText('Public klasörü')).toHaveValue('web');
  expect(screen.getByLabelText('Algılanan tür')).toHaveValue('php');
  expect(screen.getByLabelText('PHP sürümü')).toHaveValue('8.3');

  await userEvent.click(save());
  await waitFor(() => expect(calls.some(([c]) => c === 'sites_update')).toBe(true));
  expect(calls.find(([c]) => c === 'sites_update')?.[1]).toEqual({
    id: 'shop',
    form: {
      name: 'Shop',
      domain: 'shop.test',
      aliases: ['www.shop.test'],
      path: '/projects/Other',
      publicPath: 'web',
      kind: 'php',
      php: '8.3',
      ssl: true,
      forceHttps: true,
      maxBodySize: '256m',
    },
  });
});

test('blocked disables saving without claiming the form is busy', async () => {
  setup({ initial: shop, blocked: true });
  const button = save();
  expect(button).toBeDisabled();
  // Not "saving": no spinner, no busy state, and the way out stays open.
  expect(button).not.toHaveAttribute('aria-busy');
  expect(screen.getByRole('button', { name: 'İptal' })).toBeEnabled();
  await userEvent.type(screen.getByLabelText('Site adı'), '!');
  expect(screen.getByLabelText('Site adı')).toHaveValue('Shop!');
});
