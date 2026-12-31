import type { CatalogEntry, CatalogVersion } from '../types';

/** A listed version nobody installed; `over` says what is different about it. */
export const catalogVersion = (over: Partial<CatalogVersion> & { version: string }): CatalogVersion => ({
  series: null,
  isDefault: false,
  lts: false,
  installed: false,
  path: over.installed ? '/x' : null,
  replacedBy: null,
  sharesData: false,
  bytes: null,
  ...over,
});

export const catalogEntry = (over: Partial<CatalogEntry> & Pick<CatalogEntry, 'id' | 'name'>): CatalogEntry => ({
  kind: 'runtime',
  versions: [],
  updates: [],
  newSeries: [],
  ...over,
});
