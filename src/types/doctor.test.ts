import type { CheckId, FixId } from './doctor';

/**
 * The two unions mirror `src-tauri/src/doctor/finding.rs`, where serde renames every variant to
 * camelCase. Nothing in TypeScript can see that file, so they are pinned here instead: a
 * `Record<Union, true>` literal refuses a missing key *and* an unknown one, so adding, renaming
 * or dropping a variant in `doctor.ts` breaks `pnpm typecheck` in this file — a human reads the
 * diff instead of the user meeting an unknown `id` at runtime.
 */
const CHECK_IDS: Record<CheckId, true> = {
  portConflict: true,
  portNotListening: true,
  resolverMissing: true,
  resolverStale: true,
  resolverForeign: true,
  dnsNotRunning: true,
  dnsNotAnswering: true,
  caMissing: true,
  caUntrusted: true,
  caExpiring: true,
  firefoxPolicy: true,
  pathMissing: true,
  pathStale: true,
  pathBroken: true,
  orphanProcess: true,
  diskLow: true,
  mysqlCrash: true,
  certificateExpiring: true,
  sitesUnreadable: true,
  leftover: true,
  firewall: true,
  staleTemp: true,
  allGood: true,
};

const FIX_IDS: Record<FixId, true> = {
  installResolvers: true,
  trustCa: true,
  applyFirefoxPolicy: true,
  enablePath: true,
  startDns: true,
  restartDns: true,
  restartNginx: true,
  stopProcess: true,
  sweepStaleTemps: true,
};

test('CheckId mirrors the 23 Rust variants and FixId the 9 fixes', () => {
  expect(Object.keys(CHECK_IDS)).toHaveLength(23);
  expect(Object.keys(FIX_IDS)).toHaveLength(9);
});
