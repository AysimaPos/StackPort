import { useState } from 'react';
import { Button } from '../../components/Button/Button';
import { Icon } from '../../components/Icon/Icon';
import { serviceHue } from '../../components/ServiceTile/serviceHue';
import { ServiceTile } from '../../components/ServiceTile/ServiceTile';
import { StateLabel } from '../../components/StateLabel/StateLabel';
import { t } from '../../i18n';
import { displayName } from '../../lib/names';
import type { ServiceStatus } from '../../types';
import styles from './ServiceCard.module.css';
import { serviceBusyLabel } from './serviceStateLabel';

interface ServiceCardProps {
  service: ServiceStatus;
  busy: boolean;
  onStart: (id: string) => void;
  onStop: (id: string) => void;
  onRestart: (id: string) => void;
  onReload: (id: string) => void;
  onAutostart: (id: string, enabled: boolean) => void;
}

export function ServiceCard({
  service,
  busy,
  onStart,
  onStop,
  onRestart,
  onReload,
  onAutostart,
}: ServiceCardProps) {
  const [showDetails, setShowDetails] = useState(false);
  const starting = service.state === 'starting';
  const stopping = service.state === 'stopping';
  // A service on its way down keeps the stop-side buttons: a disabled "Başlat" under something
  // that is clearly shutting down reads as a bug, not as a state.
  const stopSide = service.state === 'running' || stopping;
  const disabled = busy || starting || stopping;
  const failed = service.state === 'failed';
  const detailsOpen = showDetails || failed;
  // The name usually already carries the version ("Nginx 1.30.5"); it is repeated only when it
  // does not ("PHP-FPM 8.4").
  const showVersion = !!service.version && !service.name.includes(service.version);
  const details = service.error?.details;
  return (
    <article className={styles.card} aria-label={displayName(service)}>
      <ServiceTile kind={serviceHue(service.id)} />
      <div className={styles.identity}>
        <h3 className={styles.name}>
          {displayName(service)}
          {showVersion ? (
            <>
              {' '}
              <span className={styles.version}>{service.version}</span>
            </>
          ) : null}
        </h3>
        <StateLabel state={service.state} />
      </div>
      <dl className={styles.facts}>
        <dt>{t('services.endpoint')}</dt>
        <dd title={service.endpoint ?? undefined}>{service.endpoint ?? '—'}</dd>
        <dt>{t('services.pid')}</dt>
        <dd>{service.pid ?? '—'}</dd>
        {service.restarts > 0 ? (
          <>
            <dt>{t('services.restarts')}</dt>
            <dd>{service.restarts}</dd>
          </>
        ) : null}
      </dl>
      <label className={styles.autostart}>
        <input
          type="checkbox"
          checked={service.autostart}
          onChange={(e) => onAutostart(service.id, e.target.checked)}
        />
        {t('services.autostart')}
      </label>
      <div className={styles.actions}>
        {stopSide ? (
          <>
            {service.supportsReload ? (
              <Button size="sm" variant="ghost" onClick={() => onReload(service.id)} disabled={disabled}>
                {t('services.reload')}
              </Button>
            ) : null}
            <Button size="sm" onClick={() => onRestart(service.id)} disabled={disabled}>
              {t('services.restart')}
            </Button>
            <Button
              size="sm"
              onClick={() => onStop(service.id)}
              disabled={disabled}
              loading={busy || stopping}
            >
              <Icon name="stop" size={12} />
              {serviceBusyLabel(service.state) ?? t('services.stop')}
            </Button>
          </>
        ) : (
          <Button
            size="sm"
            variant="tinted"
            onClick={() => onStart(service.id)}
            disabled={disabled}
            loading={busy || starting}
          >
            <Icon name="play" size={12} />
            {serviceBusyLabel(service.state) ?? t('services.start')}
          </Button>
        )}
      </div>
      {service.message || service.pendingVersion || details ? (
        <div className={styles.more}>
          {service.message ? (
            <p className={failed ? styles.error : styles.message}>{service.message}</p>
          ) : null}
          {service.pendingVersion ? (
            <p className={styles.message}>
              {t('services.pendingVersion', { version: service.pendingVersion })}
            </p>
          ) : null}
          {/* A failed service already shows its details, so the toggle would do nothing: it is
              left out rather than rendered inert. */}
          {details && !failed ? (
            <Button
              size="sm"
              variant="ghost"
              onClick={() => setShowDetails((v) => !v)}
              aria-expanded={detailsOpen}
            >
              {t('services.details')}
            </Button>
          ) : null}
          {details && detailsOpen ? <pre className={styles.details}>{details}</pre> : null}
        </div>
      ) : null}
    </article>
  );
}
