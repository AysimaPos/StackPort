import { describe, expect, test } from 'vitest';
import type { CatalogEntry, CatalogVersion } from '../../types';
import { orderPackages, orderVersions } from './packageOrder';

const versions = (...list: string[]) => list.map((version) => ({ version }) as CatalogVersion);
const names = (list: CatalogVersion[]) => list.map((v) => v.version);

describe('orderVersions', () => {
  test('puts an old version that is no longer in the catalog beside the one that replaced it', () => {
    const list = versions('8.5.13', '8.4.28', '8.3.37', '8.2.36', '8.3.35');
    expect(names(orderVersions(list))).toEqual(['8.5.13', '8.4.28', '8.3.37', '8.3.35', '8.2.36']);
  });

  test('reads the parts as numbers, and dates too', () => {
    expect(names(orderVersions(versions('8.4.9', '8.4.10', '10.0.1')))).toEqual(['10.0.1', '8.4.10', '8.4.9']);
    expect(names(orderVersions(versions('2026-09-16', '2026-12-03')))).toEqual(['2026-12-03', '2026-09-16']);
  });

  test('leaves the list it was given alone', () => {
    const list = versions('1.0.0', '2.0.0');
    orderVersions(list);
    expect(names(list)).toEqual(['1.0.0', '2.0.0']);
  });
});

test('orderPackages keeps the order of the catalog inside a kind', () => {
  const entry = (id: string, kind: CatalogEntry['kind']) => ({ id, kind }) as CatalogEntry;
  const list = [entry('cacert', 'tool'), entry('php', 'runtime'), entry('phpmyadmin', 'webApp'), entry('nginx', 'runtime'), entry('node', 'tool')];
  expect(orderPackages(list).map((e) => e.id)).toEqual(['php', 'nginx', 'phpmyadmin', 'cacert', 'node']);
});
