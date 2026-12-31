import { mockIPC } from '@tauri-apps/api/mocks';
import { useLogsStore } from './logs';

beforeEach(() =>
  useLogsStore.setState({
    sources: [],
    selectedId: null,
    text: '',
    nextOffset: null,
    truncated: false,
    follow: true,
  }),
);

test('loadSources populates the source list', async () => {
  mockIPC((cmd) =>
    cmd === 'logs_sources'
      ? [{ id: 'site:shop:access', label: 'shop.test', labelKey: 'site.access', series: null, path: '/l/a.log', group: 'site', siteId: 'shop' }]
      : undefined,
  );

  await useLogsStore.getState().loadSources();

  expect(useLogsStore.getState().sources).toHaveLength(1);
});

test('select reads the source by id', async () => {
  const reads: unknown[] = [];
  mockIPC((cmd, args) => {
    if (cmd === 'logs_read') {
      reads.push(args);
      return { text: 'first\n', nextOffset: 6, size: 6, truncated: true };
    }
    return undefined;
  });

  await useLogsStore.getState().select('site:shop:access');

  expect(reads).toEqual([{ source: 'site:shop:access', offset: undefined, maxBytes: undefined }]);
  expect(useLogsStore.getState().text).toBe('first\n');
  expect(useLogsStore.getState().truncated).toBe(true);
});

test('poll continues from nextOffset with the same id', async () => {
  const reads: unknown[] = [];
  mockIPC((cmd, args) => {
    if (cmd === 'logs_read') {
      reads.push(args);
      const a = args as { offset?: number };
      return a.offset === undefined
        ? { text: 'first\n', nextOffset: 6, size: 6, truncated: true }
        : { text: 'second\n', nextOffset: 13, size: 13, truncated: false };
    }
    return undefined;
  });

  await useLogsStore.getState().select('site:shop:access');
  await useLogsStore.getState().poll();

  expect(useLogsStore.getState().text).toBe('first\nsecond\n');
  expect(reads[1]).toMatchObject({ source: 'site:shop:access', offset: 6 });
});

test('a chunk shorter than the current offset means the file was cleared or rotated, and the view restarts', async () => {
  mockIPC((cmd, args) => {
    if (cmd !== 'logs_read') return undefined;
    const a = args as { offset?: number };
    return a.offset === undefined
      ? { text: 'first\n', nextOffset: 6, size: 6, truncated: false }
      : { text: 'new\n', nextOffset: 4, size: 4, truncated: false };
  });

  await useLogsStore.getState().select('site:shop:access');
  await useLogsStore.getState().poll();

  expect(useLogsStore.getState().text).toBe('new\n');
  expect(useLogsStore.getState().nextOffset).toBe(4);
});

test('text accumulation is capped at MAX_TEXT bytes', async () => {
  const big = 'x'.repeat(512 * 1024 + 100);
  mockIPC((cmd, args) => {
    if (cmd !== 'logs_read') return undefined;
    const a = args as { offset?: number };
    return a.offset === undefined
      ? { text: '', nextOffset: 0, size: 0, truncated: false }
      : { text: big, nextOffset: big.length, size: big.length, truncated: false };
  });

  await useLogsStore.getState().select('site:shop:access');
  await useLogsStore.getState().poll();

  expect(useLogsStore.getState().text.length).toBe(512 * 1024);
});

test('clear sends the id', async () => {
  const calls: Array<[string, unknown]> = [];
  mockIPC((cmd, args) => {
    calls.push([cmd, args]);
    if (cmd === 'logs_read') return { text: 'first\n', nextOffset: 6, size: 6, truncated: false };
    return undefined;
  });

  await useLogsStore.getState().select('site:shop:access');
  await useLogsStore.getState().clear();

  expect(calls).toContainEqual(['logs_clear', { source: 'site:shop:access' }]);
  expect(useLogsStore.getState().text).toBe('');
  expect(useLogsStore.getState().nextOffset).toBe(0);
});

test('the cap sets truncated', async () => {
  const big = 'x'.repeat(512 * 1024 + 100);
  mockIPC((cmd, args) => {
    if (cmd !== 'logs_read') return undefined;
    const a = args as { offset?: number };
    return a.offset === undefined
      ? { text: '', nextOffset: 0, size: 0, truncated: false }
      : { text: big, nextOffset: big.length, size: big.length, truncated: false };
  });

  await useLogsStore.getState().select('site:shop:access');
  await useLogsStore.getState().poll();

  // The note is most true exactly when the client-side cap threw the head away.
  expect(useLogsStore.getState().truncated).toBe(true);
});

test('a rotated file clears the truncation note', async () => {
  const big = 'x'.repeat(512 * 1024 + 100);
  mockIPC((cmd, args) => {
    if (cmd !== 'logs_read') return undefined;
    const a = args as { offset?: number };
    if (a.offset === undefined) return { text: '', nextOffset: 0, size: 0, truncated: false };
    if (a.offset === 0) return { text: big, nextOffset: big.length, size: big.length, truncated: false };
    // Shorter than the offset we asked from: the file was cleared or rotated outside StackPort.
    return { text: 'fresh\n', nextOffset: 6, size: 6, truncated: false };
  });

  await useLogsStore.getState().select('site:shop:access');
  await useLogsStore.getState().poll();
  expect(useLogsStore.getState().truncated).toBe(true);

  await useLogsStore.getState().poll();

  // The note would otherwise sit over a five-line fresh file claiming its head is missing.
  expect(useLogsStore.getState().text).toBe('fresh\n');
  expect(useLogsStore.getState().truncated).toBe(false);
});
