import type { Language, SetupState } from './settings';

export interface SetupInfo {
  configured: boolean;
  rootPath: string | null;
  defaultRoot: string;
  setup: SetupState | null;
  /** The chosen language, known before the settings themselves are loaded. */
  language: Language;
}
