import { hasMessage, t } from '../i18n';

/** What to call a service or a package on screen. The backend sends one name, in Turkish where
 *  it is a description ("Yerleşik DNS"); those follow the language here, product names stay. */
export function displayName({ id, name }: { id: string; name: string }): string {
  const key = `name.${id}`;
  return hasMessage(key) ? t(key) : name;
}
