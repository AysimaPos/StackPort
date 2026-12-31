/** Every route a `SystemDoctorFinding.link` is allowed to point at. The router has no `*` route,
 *  so an unknown value would drop the user on an empty page — and react-router's `<Link>` would
 *  happily take an absolute URL. */
const ROUTES: readonly string[] = ['/ssl', '/dns', '/sites', '/mysql', '/settings'];

/**
 * The one guard for `finding.link`, shared by the Doctor page's rows and the Dashboard's summary
 * card so the two surfaces that render the same field cannot drift apart. `null` means "render no
 * link at all".
 *
 * It lives in its own file rather than next to `FindingRow`, because `pnpm lint` runs with
 * `--max-warnings 0` and `react-refresh/only-export-components` refuses a `.tsx` that exports
 * both a component and a plain function (the `serviceStateLabel.ts` / `consequenceLabel.ts`
 * precedent).
 */
export function inAppLink(link: string | null): string | null {
  return link !== null && ROUTES.includes(link) ? link : null;
}
