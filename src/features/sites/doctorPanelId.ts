/** The DOM id of a site's doctor panel.
 *
 * It lives in its own module because both halves of the disclosure need it and neither may own
 * it: `DoctorPanel` puts it on the `<section>`, `SiteCard`'s button points `aria-controls` at it,
 * and a component file cannot export a plain helper without breaking fast refresh.
 */
export const panelId = (siteId: string): string => `site-doctor-${siteId}`;
