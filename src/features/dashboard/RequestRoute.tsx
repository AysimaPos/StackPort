import { useState } from 'react';
import { Link } from 'react-router';
import { Button } from '../../components/Button/Button';
import { Icon, type IconName } from '../../components/Icon/Icon';
import { StatusDot } from '../../components/StatusDot/StatusDot';
import { t } from '../../i18n';
import { ipc } from '../../lib/ipc';
import { useServicesStore } from '../../stores/services';
import { notifyError, reportError } from '../../stores/toasts';
import type { ServiceStatus, SiteView } from '../../types';
import styles from './RequestRoute.module.css';
import { routeOf, type Route, type RouteInput, type RouteStop, type StopKind } from './route';

const icons: Record<StopKind, IconName> = {
  browser: 'browser',
  dns: 'compass',
  nginx: 'server',
  php: 'code',
  mysql: 'database',
};

interface RequestRouteProps extends Omit<RouteInput, 'site'> {
  sites: SiteView[];
  services: ServiceStatus[];
}

/** How a site's request travels through this Mac, and where it stops when something is down. */
export function RequestRoute({ sites, ...environment }: RequestRouteProps) {
  const [chosen, setChosen] = useState<string | null>(null);
  // A removed site falls back to the first one instead of leaving an empty route behind.
  const site = sites.find((s) => s.site.id === chosen) ?? sites[0] ?? null;
  const route = routeOf({ ...environment, site });
  const ready = !route.problem && !route.moving;
  // Nginx answers but has no folder to serve: the request does get there, and no further.
  const stuckAt = route.problem?.at === 'folder' ? route.reach : route.reach + 1;
  return (
    <section className={styles.route} aria-label={t('route.label')}>
      <header className={styles.header}>
        <div className={styles.words} aria-live="polite">
          <h2 className={styles.headline}>{headline(route)}</h2>
          <p className={styles.detail}>{explanation(route)}</p>
        </div>
        <div className={styles.actions}>
          {sites.length > 1 ? (
            <select
              className={styles.select}
              aria-label={t('route.site')}
              value={site?.site.id}
              onChange={(e) => setChosen(e.target.value)}
            >
              {sites.map((s) => (
                <option key={s.site.id} value={s.site.id}>
                  {s.site.domain}
                </option>
              ))}
            </select>
          ) : null}
          <NextStep route={route} site={site} ready={ready} />
        </div>
      </header>
      {/* A new key per site replays the light along the new route. */}
      <ol className={styles.stops} key={site?.site.id ?? 'environment'}>
        {route.stops.map((stop, index) => (
          <li
            key={stop.kind}
            className={`${styles.stop} ${styles[stop.kind]}`}
            data-lit={stop.state === 'running'}
            data-line={index < route.reach ? 'open' : 'cut'}
            data-next={route.stops[index + 1]?.kind}
            data-stuck={!!route.problem && index === stuckAt}
          >
            <Stop stop={stop} />
          </li>
        ))}
      </ol>
    </section>
  );
}

function Stop({ stop }: { stop: RouteStop }) {
  const content = (
    <>
      <span className={styles.tile}>
        <Icon name={icons[stop.kind]} size={22} />
      </span>
      <span className={styles.name}>{stop.kind === 'browser' ? t('route.browser') : stop.name}</span>
      {stop.kind === 'browser' ? null : (
        <>
          {' '}
          <span className={styles.state}>
            <StatusDot state={stop.state === 'missing' ? 'stopped' : stop.state} />
            {stop.state === 'missing' ? t('route.notInstalled') : t(`services.state.${stop.state}`)}
          </span>{' '}
          {stop.detail ? <span className={styles.meta}>{stop.detail}</span> : null}
        </>
      )}
    </>
  );
  if (stop.kind === 'browser') return <div className={styles.body}>{content}</div>;
  return (
    <Link className={styles.body} to={stop.state === 'missing' ? '/services' : `/${stop.kind}`}>
      {content}
    </Link>
  );
}

/** The one thing worth doing next, given how far the request gets. */
function NextStep({ route, site, ready }: { route: Route; site: SiteView | null; ready: boolean }) {
  const [starting, setStarting] = useState(false);
  const { problem } = route;
  const startAll = async () => {
    setStarting(true);
    try {
      await useServicesStore.getState().startAll();
    } catch (error) {
      notifyError(error);
    } finally {
      setStarting(false);
    }
  };
  if (problem?.at === 'folder') return <NextLink to="/sites">{t('route.goSites')}</NextLink>;
  if (problem?.reason === 'missing') return <NextLink to="/services">{t('route.install')}</NextLink>;
  if (problem)
    return (
      <Button className={styles.next} loading={starting} onClick={() => void startAll()}>
        <Icon name="play" size={13} />
        {t('services.startAll')}
      </Button>
    );
  if (!site) return <NextLink to="/sites">{t('route.addSite')}</NextLink>;
  return (
    <Button
      className={styles.next}
      disabled={!ready}
      onClick={() => void ipc.systemOpenUrl(site.url).catch(reportError)}
    >
      {t('route.openSite')}
      <Icon name="arrow-up-right" size={14} />
    </Button>
  );
}

function NextLink({ to, children }: { to: string; children: string }) {
  return (
    <Link className={styles.nextLink} to={to}>
      {children}
    </Link>
  );
}

function headline({ problem, moving }: Route): string {
  if (problem?.at === 'folder') return t('route.folder', { name: problem.name });
  if (problem)
    return t(`route.${problem.reason}`, { name: problem.name, effect: t(`route.effect.${problem.at}`) });
  return t(moving ? 'route.moving' : 'route.ready');
}

function explanation({ problem, moving, address }: Route): string {
  if (problem) return t('route.brokenDetail', { address });
  return moving ? t('route.movingDetail') : t('route.readyDetail', { address });
}
