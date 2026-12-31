import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { mockIPC } from '@tauri-apps/api/mocks';
import { LogsPage } from './LogsPage';
import { useLogsStore } from '../../stores/logs';
import type { LogSource } from '../../types';

beforeEach(() =>
  useLogsStore.setState({
    sources: [],
    selectedId: null,
    text: '',
    nextOffset: null,
    truncated: false,
    follow: false,
  }),
);

test('lists sources and shows the selected tail', async () => {
  mockIPC((cmd) => {
    if (cmd === 'logs_sources')
      return [
        {
          id: '/l/error.log',
          label: 'Nginx 1.30.5 — error.log',
          labelKey: 'unknown',
          series: null,
          path: '/l/error.log',
          group: 'nginx',
        },
      ];
    if (cmd === 'logs_read')
      return { text: '2026/09/16 [notice] start worker\n', nextOffset: 33, size: 33, truncated: false };
    return undefined;
  });
  render(<LogsPage />);
  await userEvent.click(await screen.findByRole('button', { name: 'Nginx 1.30.5 — error.log' }));
  expect(await screen.findByText(/start worker/)).toBeInTheDocument();
});

test('group headings are translated, and an unknown group falls back to its id', async () => {
  mockIPC((cmd) => {
    if (cmd === 'logs_sources')
      return [
        { id: '/l/e.log', label: 'Nginx — error.log', labelKey: 'unknown', series: null, path: '/l/e.log', group: 'nginx' },
        {
          id: '/l/f.log',
          label: 'PHP-FPM 8.4 — out.log',
          labelKey: 'unknown',
          series: null,
          path: '/l/f.log',
          group: 'php-fpm',
        },
        { id: '/l/a.log', label: 'StackPort', labelKey: 'unknown', series: null, path: '/l/a.log', group: 'app' },
        { id: '/l/x.log', label: 'Bir şey', labelKey: 'unknown', series: null, path: '/l/x.log', group: 'redis' },
      ];
    return undefined;
  });
  render(<LogsPage />);
  expect(await screen.findByRole('heading', { name: 'Nginx' })).toBeInTheDocument();
  expect(screen.getByRole('heading', { name: 'PHP-FPM' })).toBeInTheDocument();
  expect(screen.getByRole('heading', { name: 'Uygulama' })).toBeInTheDocument();
  // A group the UI has no name for yet must still be shown, not swallowed.
  expect(screen.getByRole('heading', { name: 'redis' })).toBeInTheDocument();
});

test('source labels come from the i18n table when a key exists', async () => {
  mockIPC((cmd) =>
    cmd === 'logs_sources'
      ? [
          { id: '/r/logs/php/8.4/php-fpm.log', label: 'PHP-FPM 8.4 — php-fpm.log', labelKey: 'php.fpm', series: '8.4', path: '/r/logs/php/8.4/php-fpm.log', group: 'php-fpm' },
          { id: '/r/logs/mysql/error.log', label: 'MySQL — error.log', labelKey: 'unknown', series: null, path: '/r/logs/mysql/error.log', group: 'mysql' },
        ]
      : undefined,
  );
  render(<LogsPage />);
  expect(await screen.findByRole('button', { name: 'PHP-FPM 8.4 süreç logu' })).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'MySQL — error.log' })).toBeInTheDocument();
});

test('site sources appear under a Siteler heading with their translated labels', async () => {
  mockIPC((cmd) =>
    cmd === 'logs_sources'
      ? [
          {
            id: 'site:shop:laravel',
            label: 'shop.test',
            labelKey: 'site.laravel',
            series: null,
            path: '/projects/shop/storage/logs/laravel.log',
            group: 'site',
            siteId: 'shop',
          },
        ]
      : undefined,
  );
  render(<LogsPage />);
  expect(await screen.findByRole('heading', { name: 'Siteler' })).toBeInTheDocument();
  expect(screen.getByRole('button', { name: 'shop.test: laravel.log' })).toBeInTheDocument();
});

test('selecting a source sends its id, never its path', async () => {
  const reads: unknown[] = [];
  mockIPC((cmd, args) => {
    if (cmd === 'logs_sources')
      return [
        {
          id: 'site:shop:access',
          label: 'shop.test',
          labelKey: 'site.access',
          series: null,
          path: '/l/nginx/sites/shop.access.log',
          group: 'site',
          siteId: 'shop',
        },
      ];
    if (cmd === 'logs_read') {
      reads.push(args);
      return { text: '', nextOffset: 0, size: 0, truncated: false };
    }
    return undefined;
  });
  render(<LogsPage />);
  await userEvent.click(await screen.findByRole('button', { name: 'shop.test: erişim logu' }));
  expect(reads).toEqual([{ source: 'site:shop:access', offset: undefined, maxBytes: undefined }]);
});

test("Finder'da göster still uses the source's path", async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'logs_sources')
      return [
        {
          id: 'site:shop:access',
          label: 'shop.test',
          labelKey: 'site.access',
          series: null,
          path: '/l/nginx/sites/shop.access.log',
          group: 'site',
          siteId: 'shop',
        },
      ];
    if (cmd === 'logs_read') return { text: '', nextOffset: 0, size: 0, truncated: false };
    return undefined;
  });
  render(<LogsPage />);
  await userEvent.click(await screen.findByRole('button', { name: 'shop.test: erişim logu' }));
  await userEvent.click(await screen.findByRole('button', { name: "Finder'da göster" }));
  expect(calls).toContainEqual(['system_reveal', { path: '/l/nginx/sites/shop.access.log' }]);
});

const source = (name: string, file: string): LogSource => ({
  id: file,
  label: `Nginx — ${name}`,
  labelKey: 'unknown',
  series: null,
  path: file,
  group: 'nginx',
  siteId: null,
});
const twoSources: LogSource[] = [source('access.log', '/l/a.log'), source('error.log', '/l/e.log')];

test('arming the clear confirm and switching source disarms it', async () => {
  mockIPC((cmd) => {
    if (cmd === 'logs_sources') return twoSources;
    if (cmd === 'logs_read') return { text: 'line\n', nextOffset: 5, size: 5, truncated: false };
    return undefined;
  });
  render(<LogsPage />);
  await userEvent.click(await screen.findByRole('button', { name: 'Nginx — access.log' }));
  await userEvent.click(screen.getByRole('button', { name: 'Temizle' }));
  expect(screen.getByRole('button', { name: 'Evet' })).toBeInTheDocument();

  await userEvent.click(screen.getByRole('button', { name: 'Nginx — error.log' }));

  // A primed "Evet" left hanging over a different file would empty the wrong log.
  expect(screen.queryByRole('button', { name: 'Evet' })).toBeNull();
  expect(screen.getByRole('button', { name: 'Temizle' })).toBeInTheDocument();
});

test('a text longer than the cap sets the truncated note', async () => {
  const big = 'x'.repeat(512 * 1024 + 100);
  mockIPC((cmd, args) => {
    if (cmd === 'logs_sources') return twoSources;
    if (cmd !== 'logs_read') return undefined;
    const a = args as { offset?: number };
    return a.offset === undefined
      ? { text: 'head\n', nextOffset: 5, size: 5, truncated: false }
      : { text: big, nextOffset: 5 + big.length, size: 5 + big.length, truncated: false };
  });
  render(<LogsPage />);
  await userEvent.click(await screen.findByRole('button', { name: 'Nginx — access.log' }));
  expect(screen.queryByText('Yalnızca son bölüm gösteriliyor.')).toBeNull();

  await act(async () => {
    await useLogsStore.getState().poll();
  });

  expect(screen.getByText('Yalnızca son bölüm gösteriliyor.')).toBeInTheDocument();
});

test('a poll that overlaps the previous one is skipped', async () => {
  vi.useFakeTimers();
  try {
    let reads = 0;
    let settle: (v: unknown) => void = () => undefined;
    mockIPC((cmd) => {
      if (cmd === 'logs_sources') return twoSources;
      if (cmd === 'logs_read') {
        reads += 1;
        return new Promise((r) => {
          settle = r;
        });
      }
      return undefined;
    });
    useLogsStore.setState({ sources: twoSources, selectedId: '/l/a.log', nextOffset: 0, follow: true });
    render(<LogsPage />);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(1100);
    });
    expect(reads).toBe(1);
    // The second tick arrives while the first read is still out: a log that reads slower than
    // the poll interval would otherwise queue one request per second forever.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1100);
    });
    expect(reads).toBe(1);

    await act(async () => {
      settle({ text: '', nextOffset: 0, size: 0, truncated: false });
      await vi.advanceTimersByTimeAsync(1100);
    });
    expect(reads).toBe(2);
  } finally {
    vi.useRealTimers();
  }
});

/** jsdom keeps `visibilityState` on the prototype; a test drives it the way the window manager does. */
const defineVisibility = (state: DocumentVisibilityState) =>
  Object.defineProperty(document, 'visibilityState', { configurable: true, get: () => state });
const setVisibility = (state: DocumentVisibilityState) => {
  defineVisibility(state);
  document.dispatchEvent(new Event('visibilitychange'));
};

test('the follow poll stops while the document is hidden and resumes when it is visible again', async () => {
  vi.useFakeTimers();
  try {
    let reads = 0;
    mockIPC((cmd) => {
      if (cmd === 'logs_sources') return twoSources;
      if (cmd === 'logs_read') {
        reads += 1;
        return { text: '', nextOffset: 0, size: 0, truncated: false };
      }
      return undefined;
    });
    useLogsStore.setState({ sources: twoSources, selectedId: '/l/a.log', nextOffset: 0, follow: true });
    render(<LogsPage />);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(1000);
    });
    expect(reads).toBe(1);

    // Closing StackPort's window hides it instead of quitting: a hidden window that reads a file
    // every second forever is exactly the idle cost this page may not have. The event gets its
    // own `act` because React flushes the re-render (and with it the interval's teardown) when
    // `act` returns — in a browser that happens before the next tick, here it must be made to.
    await act(async () => {
      setVisibility('hidden');
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10_000);
    });
    expect(reads).toBe(1);

    await act(async () => {
      setVisibility('visible');
    });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1000);
    });
    expect(reads).toBe(2);
  } finally {
    vi.useRealTimers();
    defineVisibility('visible');
  }
});

test('the poll interval backs off after five empty reads and resets when bytes arrive', async () => {
  vi.useFakeTimers();
  try {
    let reads = 0;
    let offset = 0;
    let pending = '';
    mockIPC((cmd) => {
      if (cmd === 'logs_sources') return twoSources;
      if (cmd === 'logs_read') {
        reads += 1;
        const chunk = pending;
        pending = '';
        offset += chunk.length;
        return { text: chunk, nextOffset: offset, size: offset, truncated: false };
      }
      return undefined;
    });
    useLogsStore.setState({ sources: twoSources, selectedId: '/l/a.log', nextOffset: 0, follow: true });
    render(<LogsPage />);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(5000);
    });
    expect(reads).toBe(5);

    // Five reads that brought nothing back: the interval doubled, so the next second is quiet.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1000);
    });
    expect(reads).toBe(5);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1000);
    });
    expect(reads).toBe(6);

    pending = 'a line\n';
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000);
    });
    expect(reads).toBe(7);

    // Bytes arrived, so the file is alive again: back to one read per second.
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1000);
    });
    expect(reads).toBe(8);
  } finally {
    vi.useRealTimers();
  }
});
