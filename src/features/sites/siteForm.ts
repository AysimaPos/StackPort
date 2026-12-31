// The add/edit form's pure rules: what a draft holds, what the backend would refuse, and how a
// draft becomes the `SiteForm` DTO. Kept out of the component so the component stays markup.
import type { MessageKey } from '../../i18n';
import type { SiteForm, SiteKind, SitesView, SiteView } from '../../types';

/** The form's own state. `aliases` stays raw text while it is being typed. */
export interface Draft {
  name: string;
  domain: string;
  aliases: string;
  path: string;
  publicPath: string;
  kind: SiteKind;
  php: string | null;
  ssl: boolean;
  forceHttps: boolean;
  maxBodySize: string;
}

export const KINDS: readonly SiteKind[] = ['laravel', 'php', 'static'];
export const DETECTED_MESSAGE: Record<SiteKind, MessageKey> = {
  laravel: 'sites.detectedLaravel',
  php: 'sites.detectedPhp',
  static: 'sites.detectedStatic',
};

/** The backend's own hostname rule (`dns::resolver::valid_hostname` plus "at least two labels"). */
const DOMAIN_RE = /^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?(\.[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?)+$/;
const SIZE_RE = /^\d+[kKmMgG]?$/;

export const normalizeDomain = (raw: string): string => raw.trim().toLowerCase().replace(/\.$/, '');

/** The lowest `major.minor` a Composer constraint names as a lower bound — the frontend twin of
 *  `sites::detect::constraint_min_series`. A token introduced by `<` or `<=` is a ceiling, not a
 *  floor, so it is skipped; of the rest the smallest wins, as with `|` alternatives. */
export function constraintMinSeries(constraint: string): string | null {
  let best: [number, number] | null = null;
  for (const m of constraint.matchAll(/(<=?)?\s*v?(\d+)(?:\.(\d+))?(?:\.[\dx*]+)?/g)) {
    if (m[1]) continue;
    const series: [number, number] = [Number(m[2] ?? 0), Number(m[3] ?? 0)];
    if (!best || series[0] < best[0] || (series[0] === best[0] && series[1] < best[1])) best = series;
  }
  return best ? `${best[0]}.${best[1]}` : null;
}

export function olderThan(series: string, floor: string): boolean {
  const parse = (s: string): [number, number] => {
    const parts = s.split('.');
    return [Number(parts[0]) || 0, Number(parts[1]) || 0];
  };
  const [am, an] = parse(series);
  const [bm, bn] = parse(floor);
  return am < bm || (am === bm && an < bn);
}

export function draftOf(initial: SiteView | null, view: SitesView): Draft {
  if (!initial) {
    return {
      name: '',
      domain: '',
      aliases: '',
      path: '',
      publicPath: '',
      kind: 'laravel',
      php: view.defaultPhp ?? view.phpSeries[0] ?? null,
      ssl: true,
      forceHttps: true,
      maxBodySize: '256m',
    };
  }
  const s = initial.site;
  return {
    name: s.name,
    domain: s.domain,
    aliases: s.aliases.join(', '),
    path: s.path,
    publicPath: s.publicPath,
    kind: s.kind,
    php: s.php,
    ssl: s.ssl,
    forceHttps: s.forceHttps,
    maxBodySize: s.maxBodySize,
  };
}

export interface DraftCheck {
  /** The normalised values the form would post. */
  domain: string;
  aliases: string[];
  publicPath: string;
  /** Every suffix a domain may end in, `.localhost` included. */
  suffixes: string[];
  domainInvalid: boolean;
  domainTaken: boolean;
  publicPathInvalid: boolean;
  sizeInvalid: boolean;
  /** A non-static site whose PHP series is not installed — the backend refuses it too. */
  phpMissing: boolean;
  valid: boolean;
}

/** Mirrors the backend's validation closely enough to stop an obviously wrong round trip; the
 *  backend stays the authority (it also owns reserved names, the path rules and canonicalisation). */
export function checkDraft(draft: Draft, view: SitesView, initial: SiteView | null): DraftCheck {
  const suffixes = Array.from(new Set([...view.tlds, 'localhost']));
  const domain = normalizeDomain(draft.domain);
  const publicPath = draft.publicPath.trim();
  // An alias that repeats the domain would be a duplicate the backend rejects.
  const aliases = Array.from(
    new Set(
      draft.aliases
        .split(',')
        .map(normalizeDomain)
        .filter((a) => a.length > 0),
    ),
  ).filter((a) => a !== domain);
  const domainInvalid = !DOMAIN_RE.test(domain) || !suffixes.some((s) => domain.endsWith(`.${s}`));
  const domainTaken =
    !domainInvalid &&
    view.sites.some(
      (s) =>
        s.site.id !== initial?.site.id &&
        (s.site.domain.toLowerCase() === domain || s.site.aliases.some((a) => a.toLowerCase() === domain)),
    );
  const publicPathInvalid = publicPath.startsWith('/') || publicPath.split('/').includes('..');
  const sizeInvalid = !SIZE_RE.test(draft.maxBodySize.trim());
  const phpMissing = draft.kind !== 'static' && (draft.php === null || !view.phpSeries.includes(draft.php));
  return {
    domain,
    aliases,
    publicPath,
    suffixes,
    domainInvalid,
    domainTaken,
    publicPathInvalid,
    sizeInvalid,
    phpMissing,
    valid:
      draft.path.trim().length > 0 &&
      draft.name.trim().length > 0 &&
      !domainInvalid &&
      !domainTaken &&
      !publicPathInvalid &&
      !sizeInvalid &&
      !phpMissing,
  };
}

export function toForm(draft: Draft, check: DraftCheck): SiteForm {
  return {
    name: draft.name.trim(),
    domain: check.domain,
    aliases: check.aliases,
    path: draft.path.trim(),
    publicPath: check.publicPath,
    kind: draft.kind,
    php: draft.kind === 'static' ? null : draft.php,
    ssl: draft.ssl,
    // A site without a certificate has nothing to redirect to, whatever the box last held.
    forceHttps: draft.ssl && draft.forceHttps,
    maxBodySize: draft.maxBodySize.trim(),
  };
}
