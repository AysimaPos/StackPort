import { t } from '../../i18n';
import type { SiteView } from '../../types';

/** What a site runs on, in one phrase: "Laravel, PHP 8.4", "PHP 8.3" or "Statik". */
export function siteKindLabel({ site, phpEffective }: SiteView): string {
  if (site.kind === 'static') return t('sites.kind.static');
  const php = phpEffective ? `PHP ${phpEffective}` : 'PHP';
  return site.kind === 'php' ? php : `${t(`sites.kind.${site.kind}`)}, ${php}`;
}
