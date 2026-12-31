import type { IconName } from '../components/Icon/Icon';
import type { ServiceHue } from '../components/ServiceTile/serviceHue';
import type { MessageKey } from '../i18n';
import type { ServiceState, ServiceStatus } from '../types';

export interface NavLinkItem {
  to: string;
  label: MessageKey;
  icon: IconName;
  /** The service family the page belongs to; its live state is shown on the row. */
  service?: ServiceHue;
}

/** Every page once, in menu order. The sidebar and the command palette both read it. */
export const navigation: { title: MessageKey; links: NavLinkItem[] }[] = [
  {
    title: 'nav.workspace',
    links: [
      { to: '/', label: 'nav.dashboard', icon: 'dashboard' },
      { to: '/services', label: 'nav.services', icon: 'layers' },
    ],
  },
  {
    title: 'nav.development',
    links: [
      { to: '/php', label: 'nav.php', icon: 'code', service: 'php' },
      { to: '/nginx', label: 'nav.nginx', icon: 'server', service: 'nginx' },
      { to: '/mysql', label: 'nav.mysql', icon: 'database', service: 'mysql' },
      { to: '/sites', label: 'nav.sites', icon: 'browser' },
      { to: '/dns', label: 'nav.dns', icon: 'compass', service: 'dns' },
      { to: '/ssl', label: 'nav.ssl', icon: 'lock' },
    ],
  },
  {
    title: 'nav.management',
    links: [
      { to: '/logs', label: 'nav.logs', icon: 'terminal' },
      { to: '/settings', label: 'nav.settings', icon: 'settings' },
      { to: '/doctor', label: 'nav.doctor', icon: 'stethoscope' },
    ],
  },
];

/** What a family of services (every installed PHP series) amounts to, most urgent first. */
const URGENCY: ServiceState[] = ['failed', 'starting', 'stopping', 'running', 'stopped'];

export function familyState(services: ServiceStatus[], family: string): ServiceState | null {
  const states = services.filter((s) => s.id === family || s.id.startsWith(`${family}-`)).map((s) => s.state);
  return URGENCY.find((state) => states.includes(state)) ?? null;
}
