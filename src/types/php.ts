import type { IpcErrorPayload } from './errors';

export interface PhpIniSettings {
  memoryLimit: string;
  uploadMaxFilesize: string;
  postMaxSize: string;
  maxExecutionTime: number;
  maxInputVars: number;
  displayErrors: boolean;
  errorReporting: string;
  timezone: string;
  opcacheEnable: boolean;
  opcacheValidateTimestamps: boolean;
}

/** The three values the form offers. The backend accepts only these on save, but it *reads*
 *  whatever the pool file holds, so `FpmPoolSettings.pm` is deliberately wider than this. */
export type FpmProcessManager = 'dynamic' | 'static' | 'ondemand';

export interface FpmPoolSettings {
  /** Whatever `pm =` says in php-fpm.conf — a hand-edited file can hold any word, and the view
   *  has to survive it; `php_save_pool`'s validator is what refuses an unknown value, on save. */
  pm: string;
  maxChildren: number;
  startServers: number;
  minSpareServers: number;
  maxSpareServers: number;
  maxRequests: number;
  requestTerminateTimeout: number;
}

export interface PhpConfigView {
  series: string;
  version: string;
  iniPath: string;
  fpmPath: string;
  ini: string;
  settings: PhpIniSettings;
  fpm: string;
  pool: FpmPoolSettings;
  extensions: string[];
  running: boolean;
}

export interface PhpSaveResult {
  view: PhpConfigView;
  output: string;
  reloaded: boolean;
  reloadError: IpcErrorPayload | null;
}
