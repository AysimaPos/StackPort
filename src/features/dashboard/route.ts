import type { Ports, ServiceState, ServiceStatus, SiteView } from '../../types';

export type StopKind = 'browser' | 'dns' | 'nginx' | 'php' | 'mysql';
/** `missing` is a service the site needs and this Mac does not have. */
export type StopState = ServiceState | 'missing';

export interface RouteStop {
  kind: StopKind;
  name: string;
  state: StopState;
  detail: string | null;
}

export interface RouteProblem {
  /** `folder`: every service answers, but Nginx has nothing to serve. */
  at: Exclude<StopKind, 'browser'> | 'folder';
  reason: 'stopped' | 'failed' | 'missing';
  name: string;
}

export interface Route {
  /** What the user types into the browser, without the scheme. */
  address: string;
  stops: RouteStop[];
  /** Index of the last stop a request gets to right now. */
  reach: number;
  problem: RouteProblem | null;
  /** A stop is on its way up, which is neither fine nor a problem yet. */
  moving: boolean;
}

export interface RouteInput {
  site: SiteView | null;
  services: ServiceStatus[];
  ports: Ports;
  tlds: string[];
  defaultPhp: string | null;
}

const browser: RouteStop = { kind: 'browser', name: '', state: 'running', detail: null };

/** The way one request takes through this Mac, and how far it gets at the moment. */
export function routeOf({ site, services, ports, tlds, defaultPhp }: RouteInput): Route {
  const anyAddress = `*.${tlds[0] ?? 'test'}`;
  const address = site ? site.url.replace(/^https?:\/\//, '').replace(/\/$/, '') : anyAddress;
  const secure = site ? site.httpsUrl !== null : true;
  const dynamic = site?.site.kind !== 'static';
  const series = site ? site.phpEffective : defaultPhp;
  const mysql = services.find((s) => s.id.startsWith('mysql'));

  const stop = (kind: RouteStop['kind'], id: string, name: string, detail: string | null): RouteStop => {
    const service = services.find((s) => s.id === id);
    return { kind, name, state: service?.state ?? 'missing', detail: service ? detail : null };
  };

  const stops = [browser];
  // macOS resolves `*.localhost` itself.
  if (!site?.site.domain.endsWith('.localhost')) {
    const suffix = site ? `*.${site.site.domain.split('.').pop()}` : anyAddress;
    stops.push(stop('dns', 'dns', 'DNS', suffix));
  }
  stops.push(stop('nginx', 'nginx', 'Nginx', secure ? `HTTPS ${ports.https}` : `HTTP ${ports.http}`));
  if (dynamic) {
    const id = `php-${series ?? ''}`;
    const version = services.find((s) => s.id === id)?.version ?? null;
    stops.push(stop('php', id, series ? `PHP ${series}` : 'PHP', version));
    if (mysql) stops.push(stop('mysql', mysql.id, 'MySQL', String(ports.mysql)));
  }

  const firstDown = stops.findIndex((s) => s.state !== 'running');
  const down = stops.filter((s) => s.state === 'stopped' || s.state === 'failed' || s.state === 'missing');
  const culprit = down.find((s) => s.state === 'failed') ?? down[0];
  const folderGone = site !== null && !site.folderExists;
  const nginxAt = stops.findIndex((s) => s.kind === 'nginx');

  let reach = firstDown === -1 ? stops.length - 1 : firstDown - 1;
  if (folderGone) reach = Math.min(reach, nginxAt);

  let problem: RouteProblem | null = null;
  if (culprit) {
    problem = {
      at: culprit.kind as RouteProblem['at'],
      reason: culprit.state as RouteProblem['reason'],
      name: culprit.name,
    };
  } else if (folderGone) {
    problem = { at: 'folder', reason: 'missing', name: site.site.name };
  }
  return {
    address,
    stops,
    reach,
    problem,
    moving: stops.some((s) => s.state === 'starting' || s.state === 'stopping'),
  };
}
