import type { IconName } from '../../components/Icon/Icon';
import { serviceHue, type ServiceHue } from '../../components/ServiceTile/serviceHue';
import { t } from '../../i18n';
import { displayName } from '../../lib/names';
import type { ServiceStatus, SitesView } from '../../types';
import { navigation } from '../navigation';

export type ServiceVerb = 'start' | 'stop' | 'restart';

export type CommandAction =
  | { type: 'go'; to: string }
  | { type: 'open'; url: string }
  | { type: 'service'; id: string; verb: ServiceVerb };

export type CommandGroup = 'pages' | 'sites' | 'services';

export interface Command {
  id: string;
  group: CommandGroup;
  title: string;
  /** Shown beside the title and searched as well, e.g. a site's address. */
  detail: string | null;
  icon: IconName;
  hue: ServiceHue | null;
  action: CommandAction;
}

export interface PaletteInput {
  services: ServiceStatus[];
  sites: SitesView | null;
}

const VERBS: Partial<Record<ServiceStatus['state'], ServiceVerb[]>> = {
  running: ['stop', 'restart'],
  stopped: ['start'],
  failed: ['start'],
};

/** Everything that can be done from the keyboard right now. What would only fail (opening a site
 *  while Nginx is down, stopping a stopped service) is not offered. */
export function paletteCommands({ services, sites }: PaletteInput): Command[] {
  const pages = navigation.flatMap((group) =>
    group.links.map(
      (link): Command => ({
        id: `go:${link.to}`,
        group: 'pages',
        title: t(link.label),
        detail: null,
        icon: link.icon,
        hue: null,
        action: { type: 'go', to: link.to },
      }),
    ),
  );
  const nginx = services.find((service) => service.id === 'nginx');
  const answering = nginx ? nginx.state === 'running' : sites?.nginxRunning;
  const openable = answering ? (sites?.sites ?? []) : [];
  const open = openable.map(
    (site): Command => ({
      id: `open:${site.site.id}`,
      group: 'sites',
      title: t('palette.openSite', { name: site.site.name }),
      detail: site.site.domain,
      icon: 'browser',
      hue: null,
      action: { type: 'open', url: site.url },
    }),
  );
  const control = services.flatMap((service) =>
    (VERBS[service.state] ?? []).map(
      (verb): Command => ({
        id: `${verb}:${service.id}`,
        group: 'services',
        title: t('palette.service', { name: displayName(service), action: t(`services.${verb}`) }),
        detail: null,
        icon: verb === 'start' ? 'play' : verb === 'stop' ? 'stop' : 'refresh',
        hue: serviceHue(service.id),
        action: { type: 'service', id: service.id, verb },
      }),
    ),
  );
  return [...pages, ...open, ...control];
}

/** Lower case without Turkish marks, so "baslat", "BAŞLAT" and "Başlat" are one word. */
const fold = (text: string): string =>
  text.toLocaleLowerCase('tr').normalize('NFD').replace(/\p{M}/gu, '').replace(/ı/g, 'i');

/** The commands that contain every typed word, in their own order. */
export function matchCommands(commands: Command[], query: string): Command[] {
  const words = fold(query).split(/\s+/).filter(Boolean);
  return commands.filter((command) => {
    const text = fold(`${command.title} ${command.detail ?? ''}`);
    return words.every((word) => text.includes(word));
  });
}
