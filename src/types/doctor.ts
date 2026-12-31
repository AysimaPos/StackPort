import type { Severity } from './sites';

/** Mirrors `doctor::finding::CheckId`. Pinned against a literal list in `doctor.test.ts`. */
export type CheckId =
  | 'portConflict'
  | 'portNotListening'
  | 'resolverMissing'
  | 'resolverStale'
  | 'resolverForeign'
  | 'dnsNotRunning'
  | 'dnsNotAnswering'
  | 'caMissing'
  | 'caUntrusted'
  | 'caExpiring'
  | 'firefoxPolicy'
  | 'pathMissing'
  | 'pathStale'
  | 'pathBroken'
  | 'orphanProcess'
  | 'diskLow'
  | 'mysqlCrash'
  | 'certificateExpiring'
  | 'sitesUnreadable'
  | 'leftover'
  | 'firewall'
  | 'staleTemp'
  | 'allGood';

/** The nine one-click repairs `doctor_fix` dispatches. Mirrors `doctor::finding::FixId`. */
export type FixId =
  | 'installResolvers'
  | 'trustCa'
  | 'applyFirefoxPolicy'
  | 'enablePath'
  | 'startDns'
  | 'restartDns'
  | 'restartNginx'
  | 'stopProcess'
  | 'sweepStaleTemps';

/**
 * One system-doctor finding. Named apart from `sites.ts`'s `Finding`, which the *site* doctor
 * owns on both sides of the IPC boundary (controller ruling Q1): `src/types/index.ts` re-exports
 * both files with `export *`, so each name may be defined exactly once.
 *
 * Every optional is an explicit `null` on the wire (the Rust struct has no
 * `skip_serializing_if`), never a missing key.
 */
export interface SystemDoctorFinding {
  id: CheckId;
  /** What a fix acts on: a TLD, a pid, a port, a certificate name, a tool. */
  key: string | null;
  severity: Severity;
  title: string;
  detail: string;
  fix: FixId | null;
  /** True when applying `fix` opens macOS's administrator password dialog. */
  needsAdmin: boolean;
  /** A command for the *user* to run. StackPort never runs it. */
  command: string | null;
  /** An in-app route ('/ssl', '/dns', '/sites', '/mysql', '/settings') or null. Never a URL. */
  link: string | null;
}

export interface SeverityCounts {
  ok: number;
  info: number;
  warn: number;
  error: number;
}

export interface SystemDoctorReport {
  findings: SystemDoctorFinding[];
  counts: SeverityCounts;
  /** RFC 3339, local time. */
  checkedAt: string;
}
