import type { CatalogEntry, CatalogVersion, PackageKind } from '../../types';

const RANK: Record<PackageKind, number> = { runtime: 0, webApp: 1, tool: 2 };

/** What runs comes first, what helps comes last; inside a kind the catalog's own order stays. */
export function orderPackages(catalog: CatalogEntry[]): CatalogEntry[] {
  return [...catalog].sort((a, b) => RANK[a.kind] - RANK[b.kind]);
}

/** Newest first. An old version that left the catalog arrives at the end of the list; here it stands
 *  beside the one that replaced it. */
export function orderVersions(versions: CatalogVersion[]): CatalogVersion[] {
  return [...versions].sort((a, b) => b.version.localeCompare(a.version, 'en', { numeric: true }));
}
