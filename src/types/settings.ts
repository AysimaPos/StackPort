export type Theme = 'system' | 'light' | 'dark';
export type WindowMode = 'maximized' | 'fullscreen' | 'normal';
export type StepState = 'pending' | 'done' | 'skipped';
export type Language = 'tr' | 'en';

export interface Ports {
  http: number;
  https: number;
  mysql: number;
  dns: number;
}
export interface ServiceConfig {
  autostart: boolean;
}
export interface MysqlConfig {
  activeVersion: string | null;
  rootPassword: string;
}
export interface RestartPolicy {
  enabled: boolean;
  maxRestarts: number;
  windowSeconds: number;
}
export interface NginxSettings {
  workerProcesses: number;
  clientMaxBodySize: string;
  /** The generated phpMyAdmin vhost's own limit; separate from the http-level one. */
  phpMyAdminClientMaxBodySize: string;
  gzip: boolean;
  keepaliveTimeout: number;
}
export interface SslConfig {
  /** Whether StackPort itself wrote the Firefox enterprise-policy keys — never remove or
   *  overwrite policy keys another tool put there. */
  firefoxEnterpriseEnabledByUs: boolean;
}
export interface SetupState {
  completed: boolean;
  packages: StepState;
  dns: StepState;
  ssl: StepState;
  path: StepState;
  autostart: StepState;
}

export interface AppConfig {
  version: number;
  language: Language;
  theme: Theme;
  windowMode: WindowMode;
  startHidden: boolean;
  loginItem: boolean;
  ports: Ports;
  tlds: string[];
  defaultPhp: string | null;
  pathIntegration: boolean;
  services: Record<string, ServiceConfig>;
  mysql: MysqlConfig;
  restartPolicy: RestartPolicy;
  nginx: NginxSettings;
  ssl: SslConfig;
  setup: SetupState;
  /** Package series the user has been shown, by package id; `null` until a list was recorded. */
  seenSeries: Record<string, string[]> | null;
}

/** One field of a patch: an object is merged key by key *at every depth*, an array or a scalar
 *  replaces what is there. Mirrors `commands::settings_save::merge_patch`, which recurses into
 *  objects — a one-level `Partial<T>` would reject the nested patches that command accepts. */
type PatchValue<T> = T extends readonly unknown[]
  ? T
  : T extends object
    ? { [K in keyof T]?: PatchValue<T[K]> }
    : T;

/** Deep-partial patch merged server-side (objects merge, arrays/scalars replace). */
export type ConfigPatch = { [K in keyof AppConfig]?: PatchValue<AppConfig[K]> };

/** How the `# StackPort` block in a shell startup file looks right now. An internally tagged
 *  Rust enum whose tag is also called `state`, so `PathFileStatus.state.state` is not a typo. */
export type BlockState =
  | { state: 'missing' }
  | { state: 'ok' }
  /** Our block, but exporting a different StackPort root (an older install). */
  | { state: 'stale'; root: string }
  | { state: 'broken' }
  /** The startup file is a symlink whose target does not exist. There is nothing to read and
   *  nothing StackPort may write, so no toggle is offered over it at all. */
  | { state: 'brokenLink' };

/** One shell startup file (`~/.zshrc`, `~/.bash_profile`) — Rust `shell::path::FileStatus`. */
export interface PathFileStatus {
  path: string;
  exists: boolean;
  state: BlockState;
}

/** `supported` is false in a debug build, where `reason` says why the toggle is disabled. */
export interface LoginItemState {
  supported: boolean;
  enabled: boolean;
  reason: string | null;
}

export interface PackageSummary {
  id: string;
  name: string;
  /** Every version of this package installed right now. */
  installed: string[];
  /** The manifest's default version, or null when the manifest does not name one. */
  latest: string | null;
}

/** Everything the Settings page reads in one call. `config.mysql.rootPassword` is always `""`:
 *  the root password never crosses the IPC boundary (`hasRootPassword` is all the page learns). */
export interface SettingsView {
  config: AppConfig;
  rootPath: string;
  wwwPath: string;
  appVersion: string;
  hasRootPassword: boolean;
  loginItem: LoginItemState;
  pathIntegration: PathFileStatus[];
  phpSeries: string[];
  packages: PackageSummary[];
  /** The live my.cnf is newer than the running mysqld — survives a reload, unlike a banner. */
  restartRequired: boolean;
}

export type ConsequenceKind =
  | 'nginxRerender'
  | 'certificateReissue'
  | 'mysqlCnfPort'
  | 'mysqlRestartNeeded'
  | 'dnsRestart'
  | 'resolverRewrite'
  | 'phpShimRerender';

/** What saving a patch will do. `detail` is Turkish prose from the backend — show it, never
 *  parse it. `needsAdmin` means macOS will ask for the password. */
export interface Consequence {
  kind: ConsequenceKind;
  detail: string;
  needsAdmin: boolean;
}

/** A consequence that did not happen: `cancelled` is a declined password dialog (expected),
 *  anything else carries the backend's Turkish reason. */
export interface PendingConsequence {
  kind: ConsequenceKind;
  reason: string;
  cancelled: boolean;
}

export interface SettingsSaveResult {
  view: SettingsView;
  /** The consequences that were actually executed, planned against the facts *after* the save.
   *  `settings_preview`'s list is for the confirm modal only and may legitimately differ. */
  consequences: Consequence[];
  applied: ConsequenceKind[];
  pending: PendingConsequence[];
}
