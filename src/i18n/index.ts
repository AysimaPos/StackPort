import { tr } from './tr';
import { en } from './en';
import type { Language } from '../types';

export type MessageKey = keyof typeof tr;
const dictionaries: Record<Language, Record<MessageKey, string>> = { tr, en };
let current: Language = 'tr';

export function setLanguage(lang: Language): void {
  current = lang;
  document.documentElement.lang = lang;
}
export function getLanguage(): Language {
  return current;
}
/**
 * Whether `key` names a real message. For ids that come from the backend (log group names,
 * service kinds) the UI cannot know at compile time whether a translation exists, so it asks
 * and falls back to the raw id rather than rendering an empty heading.
 */
export function hasMessage(key: string): key is MessageKey {
  return key in tr;
}

export function t(key: MessageKey, vars?: Record<string, string | number>): string {
  const template = dictionaries[current][key] ?? dictionaries.tr[key];
  if (!vars) return template;
  return template.replace(/\{(\w+)\}/g, (_, name: string) => String(vars[name] ?? `{${name}}`));
}
