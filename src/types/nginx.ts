import type { IpcErrorPayload } from './errors';
import type { NginxSettings } from './settings';

export interface GeneratedFile {
  name: string;
  content: string;
}

export interface NginxConfigView {
  settings: NginxSettings;
  httpPort: number;
  installed: boolean;
  running: boolean;
  customPath: string;
  customHttp: string;
  generated: GeneratedFile[];
}

export interface NginxSaveResult {
  view: NginxConfigView;
  output: string;
  reloaded: boolean;
  reloadError: IpcErrorPayload | null;
}
