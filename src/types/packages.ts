export type PackageKind = 'runtime' | 'tool' | 'webApp';

export interface CatalogVersion {
  version: string;
  series: string | null;
  isDefault: boolean;
  lts: boolean;
  installed: boolean;
  path: string | null;
  /** The newer installed version that is used instead of this one. */
  replacedBy: string | null;
  /** Another installed version uses the same settings and data, so they stay when this one goes. */
  sharesData: boolean;
  /** What removing it would free; only for an installed version that has been replaced. */
  bytes: number | null;
}

/** An installed version the catalog has a newer one for (`services::updates::PackageUpdate`). */
export interface PackageUpdate {
  from: string;
  to: string;
  series: string | null;
}

/** A series the user has not been shown yet (`services::series::NewSeries`). */
export interface NewSeries {
  series: string;
  /** The version of it the catalog offers. */
  version: string;
}

export interface CatalogEntry {
  id: string;
  name: string;
  kind: PackageKind;
  versions: CatalogVersion[];
  updates: PackageUpdate[];
  newSeries: NewSeries[];
}

/** Where the active package catalog came from (`installer::catalog::CatalogInfo`). */
export interface CatalogInfo {
  source: 'bundled' | 'remote';
  /** RFC 3339 time of the cached catalog, only for a remote catalog. */
  fetchedAt: string | null;
  url: string;
}

/** What a catalog refresh came to (`installer::catalog::CatalogRefresh`). */
export interface CatalogRefresh extends CatalogInfo {
  /** `false` when the server had nothing newer than the active catalog. */
  updated: boolean;
}
