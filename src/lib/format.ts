import { getLanguage } from '../i18n';

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  const i = Math.min(units.length - 1, Math.floor(Math.log(bytes) / Math.log(1024)));
  return `${(bytes / 1024 ** i).toFixed(i === 0 ? 0 : 1)} ${units[i]}`;
}

export function formatPercent(fraction: number | null): string {
  return fraction === null ? '' : `%${Math.round(fraction * 100)}`;
}

/** Displays a hex digest as upper-case, colon-separated byte pairs. Strips any separators
 *  already present first, so a value the backend already formatted round-trips unchanged. */
export function formatFingerprint(value: string): string {
  const hex = value.replace(/[^0-9a-fA-F]/g, '');
  const pairs = hex.match(/.{1,2}/g);
  return pairs ? pairs.join(':').toUpperCase() : value;
}

/** The dates follow the language of the app, not the one the Mac is set to. */
const locale = () => (getLanguage() === 'tr' ? 'tr-TR' : 'en-GB');

/** A backend timestamp (RFC 3339) as a day; an unparsable one is shown verbatim. */
export function formatDate(value: string): string {
  const at = new Date(value);
  if (Number.isNaN(at.getTime())) return value;
  return at.toLocaleDateString(locale(), { day: 'numeric', month: 'long', year: 'numeric' });
}

/** The same with the time, to compare with "just now". */
export function formatDateTime(value: string): string {
  const at = new Date(value);
  if (Number.isNaN(at.getTime())) return value;
  const time = at.toLocaleTimeString(locale(), { hour: '2-digit', minute: '2-digit' });
  return `${formatDate(value)} ${time}`;
}
