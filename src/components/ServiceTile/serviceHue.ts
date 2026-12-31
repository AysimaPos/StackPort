import type { IconName } from '../Icon/Icon';

/** The service families that own a colour. Everything else is a `tool`. */
export type ServiceHue = 'dns' | 'nginx' | 'php' | 'mysql' | 'ssl' | 'tool';

/** One id to colour map for services ("php-8.4", "mysql-8.4") and packages ("phpmyadmin"), so a
 *  service looks the same on every screen. "phpmyadmin" is checked before "php". */
export function serviceHue(id: string): ServiceHue {
  if (id.startsWith('mysql') || id.startsWith('phpmyadmin')) return 'mysql';
  if (id.startsWith('nginx')) return 'nginx';
  if (id.startsWith('php')) return 'php';
  if (id.startsWith('dns')) return 'dns';
  if (id.startsWith('ssl') || id.startsWith('cacert')) return 'ssl';
  return 'tool';
}

export const hueIcon: Record<ServiceHue, IconName> = {
  dns: 'compass',
  nginx: 'server',
  php: 'code',
  mysql: 'database',
  ssl: 'lock',
  tool: 'package',
};
