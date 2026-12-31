// src/lib/ipc.ts — the only module allowed to import @tauri-apps/api/core
import { invoke } from '@tauri-apps/api/core';
import type {
  AppConfig,
  CatalogEntry,
  CatalogInfo,
  CatalogRefresh,
  ConfigPatch,
  Consequence,
  DatabaseInfo,
  Detection,
  DnsTestResult,
  DnsView,
  DoctorReport,
  EnvChange,
  FixId,
  FixResult,
  FpmPoolSettings,
  IpcErrorPayload,
  JobInfo,
  LogChunk,
  LogSource,
  MysqlSaveResult,
  MysqlSettings,
  MysqlView,
  NginxConfigView,
  NginxSaveResult,
  NginxSettings,
  PhpConfigView,
  PhpIniSettings,
  PhpSaveResult,
  SaveResult,
  ServiceStatus,
  SettingsSaveResult,
  SettingsView,
  SetupInfo,
  SiteCheck,
  SiteForm,
  SitesView,
  SslView,
  SystemDoctorReport,
  SystemInfo,
  UninstallOptions,
  UninstallStep,
} from '../types';

export class IpcError extends Error {
  readonly kind: IpcErrorPayload['kind'];
  readonly hint?: string;
  readonly details?: string;
  constructor(payload: IpcErrorPayload) {
    super(payload.message);
    this.name = 'IpcError';
    this.kind = payload.kind;
    this.hint = payload.hint;
    this.details = payload.details;
  }
}

export function toIpcError(e: unknown): IpcError {
  if (e instanceof IpcError) return e;
  if (typeof e === 'object' && e !== null && 'kind' in e && 'message' in e)
    return new IpcError(e as IpcErrorPayload);
  if (e instanceof Error) return new IpcError({ kind: 'internal', message: e.message });
  return new IpcError({ kind: 'internal', message: typeof e === 'string' ? e : 'Bilinmeyen hata' });
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(cmd, args);
  } catch (e) {
    throw toIpcError(e);
  }
}

export const ipc = {
  setupGetState: () => call<SetupInfo>('setup_get_state'),
  setupChooseRoot: () => call<string | null>('setup_choose_root'),
  setupCreateRoot: (path: string) => call<SetupInfo>('setup_create_root', { path }),
  setupComplete: () => call<SetupInfo>('setup_complete'),
  /** Always redacted: `mysql.rootPassword` is `""` on the wire, whatever is stored. */
  settingsGet: () => call<AppConfig>('settings_get'),
  settingsUpdate: (patch: ConfigPatch) => call<SettingsSaveResult>('settings_update', { patch }),
  settingsView: () => call<SettingsView>('settings_view'),
  settingsPreview: (patch: ConfigPatch) => call<Consequence[]>('settings_preview', { patch }),
  settingsSetLoginItem: (enabled: boolean) => call<SettingsView>('settings_set_login_item', { enabled }),
  settingsSetPathIntegration: (enabled: boolean) =>
    call<SettingsView>('settings_set_path_integration', { enabled }),
  settingsRerunSetup: () => call<SetupInfo>('settings_rerun_setup'),
  settingsUninstallPlan: (options: UninstallOptions) =>
    call<UninstallStep[]>('settings_uninstall_plan', { options }),
  /** Answers a job id; the steps arrive as `uninstall:step` events. */
  settingsUninstall: (options: UninstallOptions) => call<string>('settings_uninstall', { options }),
  doctorRun: () => call<SystemDoctorReport>('doctor_run'),
  doctorFix: (fix: FixId, key: string | null) => call<SystemDoctorReport>('doctor_fix', { fix, key }),
  /**
   * Brings the main window forward. **Kept deliberately** (Plan 07 Task 11 item 18) although no
   * component calls it today: the Rust command is registered in `lib.rs` and is the frontend's
   * only way to reveal the window, and its own doc comment names the two surfaces that will —
   * the setup wizard's "open" button and the uninstall's final panel. The tray reveals the
   * window from Rust and never comes through here. `ipc.test.ts` pins the command name, which
   * is what protects the pair from drifting apart.
   */
  appShowWindow: () => call<void>('app_show_window'),
  appQuit: () => call<void>('app_quit'),
  packagesCatalog: () => call<CatalogEntry[]>('packages_catalog'),
  packagesCatalogInfo: () => call<CatalogInfo>('packages_catalog_info'),
  packagesRefreshCatalog: () => call<CatalogRefresh>('packages_refresh_catalog'),
  packagesInstall: (id: string, version: string) => call<string>('packages_install', { id, version }),
  packagesUpdate: (id: string, version: string) => call<string>('packages_update', { id, version }),
  packagesUninstall: (id: string, version: string, purgeData: boolean) =>
    call<void>('packages_uninstall', { id, version, purgeData }),
  packagesRemoveReplaced: () => call<void>('packages_remove_replaced'),
  packagesDismissSeries: (id: string, series: string) =>
    call<void>('packages_dismiss_series', { id, series }),
  phpGetConfig: (series: string) => call<PhpConfigView>('php_get_config', { series }),
  phpSaveSettings: (series: string, settings: PhpIniSettings) =>
    call<PhpSaveResult>('php_save_settings', { series, settings }),
  phpSaveIni: (series: string, text: string) => call<PhpSaveResult>('php_save_ini', { series, text }),
  phpSavePool: (series: string, pool: FpmPoolSettings) =>
    call<PhpSaveResult>('php_save_pool', { series, pool }),
  phpResetIni: (series: string) => call<PhpSaveResult>('php_reset_ini', { series }),
  jobsList: () => call<JobInfo[]>('jobs_list'),
  jobsGet: (id: string) => call<JobInfo | null>('jobs_get', { id }),
  jobsCancel: (id: string) => call<void>('jobs_cancel', { id }),
  systemInfo: () => call<SystemInfo>('system_info'),
  systemOpenUrl: (url: string) => call<void>('system_open_url', { url }),
  systemReveal: (path: string) => call<void>('system_reveal', { path }),
  servicesList: () => call<ServiceStatus[]>('services_list'),
  servicesStart: (id: string) => call<ServiceStatus>('services_start', { id }),
  servicesStop: (id: string) => call<ServiceStatus>('services_stop', { id }),
  servicesRestart: (id: string) => call<ServiceStatus>('services_restart', { id }),
  servicesReload: (id: string) => call<ServiceStatus>('services_reload', { id }),
  servicesStartAll: () => call<ServiceStatus[]>('services_start_all'),
  servicesStopAll: () => call<ServiceStatus[]>('services_stop_all'),
  servicesSetAutostart: (id: string, enabled: boolean) =>
    call<ServiceStatus>('services_set_autostart', { id, enabled }),
  nginxGetConfig: () => call<NginxConfigView>('nginx_get_config'),
  nginxSaveSettings: (settings: NginxSettings) => call<NginxSaveResult>('nginx_save_settings', { settings }),
  nginxSaveCustomHttp: (text: string) => call<NginxSaveResult>('nginx_save_custom_http', { text }),
  nginxTestConfig: () => call<string>('nginx_test_config'),
  mysqlGetView: () => call<MysqlView>('mysql_get_view'),
  mysqlSaveSettings: (settings: MysqlSettings) => call<MysqlSaveResult>('mysql_save_settings', { settings }),
  mysqlSaveCnf: (text: string) => call<MysqlSaveResult>('mysql_save_cnf', { text }),
  mysqlChangeRootPassword: (current: string, next: string) =>
    call<MysqlView>('mysql_change_root_password', { current, new: next }),
  mysqlResetRootPassword: (next: string) => call<MysqlView>('mysql_reset_root_password', { new: next }),
  mysqlDatabases: () => call<DatabaseInfo[]>('mysql_databases'),
  mysqlCreateDatabase: (name: string) => call<DatabaseInfo[]>('mysql_create_database', { name }),
  mysqlDropDatabase: (name: string) => call<DatabaseInfo[]>('mysql_drop_database', { name }),
  logsSources: () => call<LogSource[]>('logs_sources'),
  logsRead: (source: string, offset?: number, maxBytes?: number) =>
    call<LogChunk>('logs_read', { source, offset, maxBytes }),
  logsClear: (source: string) => call<void>('logs_clear', { source }),
  dnsStatus: () => call<DnsView>('dns_status'),
  dnsInstallResolvers: () => call<DnsView>('dns_install_resolvers'),
  dnsAddTld: (tld: string) => call<DnsView>('dns_add_tld', { tld }),
  dnsRemoveTld: (tld: string) => call<DnsView>('dns_remove_tld', { tld }),
  dnsTest: (host: string) => call<DnsTestResult>('dns_test', { host }),
  sslStatus: () => call<SslView>('ssl_status'),
  sslTrustCa: () => call<SslView>('ssl_trust_ca'),
  sslUntrustCa: () => call<SslView>('ssl_untrust_ca'),
  sslApplyFirefoxPolicy: () => call<SslView>('ssl_apply_firefox_policy'),
  sslRemoveFirefoxPolicy: () => call<SslView>('ssl_remove_firefox_policy'),
  sslRegenerateCa: () => call<SslView>('ssl_regenerate_ca'),
  setupSkipStep: (step: string) => call<SetupInfo>('setup_skip_step', { step }),
  sitesList: () => call<SitesView>('sites_list'),
  sitesPickFolder: () => call<string | null>('sites_pick_folder'),
  sitesDetect: (path: string) => call<Detection>('sites_detect', { path }),
  sitesAdd: (form: SiteForm) => call<SaveResult>('sites_add', { form }),
  sitesUpdate: (id: string, form: SiteForm) => call<SaveResult>('sites_update', { id, form }),
  sitesRemove: (id: string) => call<SitesView>('sites_remove', { id }),
  sitesDoctor: (id: string) => call<DoctorReport>('sites_doctor', { id }),
  sitesDoctorFix: (id: string, check: SiteCheck) => call<FixResult>('sites_doctor_fix', { id, check }),
  sitesEnvPreview: (id: string) => call<EnvChange[]>('sites_env_preview', { id }),
  sitesEnvApply: (id: string, changes: EnvChange[]) => call<DoctorReport>('sites_env_apply', { id, changes }),
  sslRenewSite: (id: string) => call<SslView>('ssl_renew_site', { id }),
  systemOpenTerminal: (id: string) => call<void>('system_open_terminal', { id }),
};
