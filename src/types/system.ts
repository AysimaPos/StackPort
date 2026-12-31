export interface SystemInfo {
  osVersion: string;
  arch: string;
  cltInstalled: boolean;
  diskFreeBytes: number;
  rootPath: string | null;
  appVersion: string;
}
