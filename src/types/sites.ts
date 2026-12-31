export type SiteKind = 'laravel' | 'php' | 'static';
export type Severity = 'ok' | 'info' | 'warn' | 'error';
export type SiteCheck =
  | 'overall'
  | 'folder'
  | 'documentRoot'
  | 'env'
  | 'envUnreadable'
  | 'envInvalid'
  | 'appKey'
  | 'vendor'
  | 'permissions'
  | 'appUrl'
  | 'database'
  | 'databaseMissing'
  | 'phpVersion'
  | 'certificate'
  | 'laravelLog';

export interface Site {
  id: string;
  name: string;
  domain: string;
  aliases: string[];
  path: string;
  publicPath: string;
  kind: SiteKind;
  php: string | null;
  ssl: boolean;
  forceHttps: boolean;
  maxBodySize: string;
  createdAt: string;
}

export interface SiteForm {
  name: string;
  domain: string;
  aliases: string[];
  path: string;
  publicPath: string;
  kind: SiteKind;
  php: string | null;
  ssl: boolean;
  forceHttps: boolean;
  maxBodySize: string;
}

export interface SiteView {
  site: Site;
  url: string;
  httpUrl: string;
  httpsUrl: string | null;
  folderExists: boolean;
  phpInstalled: boolean;
  phpEffective: string | null;
  certDaysLeft: number | null;
  confPath: string;
  customDir: string;
  accessLogId: string;
  errorLogId: string;
  laravelLogId: string | null;
}

export interface SitesView {
  sites: SiteView[];
  tlds: string[];
  phpSeries: string[];
  defaultPhp: string | null;
  wwwDir: string;
  nginxInstalled: boolean;
  nginxRunning: boolean;
  composerInstalled: boolean;
  mysqlRunning: boolean;
}

export interface Detection {
  path: string;
  kind: SiteKind;
  publicPath: string;
  suggestedName: string;
  suggestedDomain: string;
  phpConstraint: string | null;
  suggestedPhp: string | null;
  hasEnv: boolean;
  hasEnvExample: boolean;
  hasVendor: boolean;
}

export interface Finding {
  check: SiteCheck;
  severity: Severity;
  title: string;
  detail: string;
  fixable: boolean;
  command: string | null;
}

export interface DoctorReport {
  siteId: string;
  findings: Finding[];
  checkedAt: string;
}

export interface FixResult {
  report: DoctorReport;
  jobId: string | null;
  command: string | null;
}

export interface SaveResult {
  site: SiteView;
  report: DoctorReport;
  nginxReloaded: boolean;
}

export interface EnvChange {
  key: string;
  from: string | null;
  to: string;
}
