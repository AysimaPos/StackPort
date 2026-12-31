import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { Icon } from '../../components/Icon/Icon';
import { serviceHue } from '../../components/ServiceTile/serviceHue';
import { ServiceTile } from '../../components/ServiceTile/ServiceTile';
import { StateLabel } from '../../components/StateLabel/StateLabel';
import { TextLink } from '../../components/TextLink/TextLink';
import { t } from '../../i18n';
import { displayName } from '../../lib/names';
import { runServiceAction } from '../../stores/serviceActions';
import { useServicesStore } from '../../stores/services';
import type { ServiceStatus } from '../../types';
import styles from './SummaryCards.module.css';

/** One toggle per service, so the most common action needs no page change. The full control
 *  surface lives on the Services page. */
export function ServicesSummaryCard({ services }: { services: ServiceStatus[] }) {
  const busy = useServicesStore((state) => state.busy);
  return (
    <Card
      title={t('dashboard.services')}
      actions={<TextLink to="/services">{t('dashboard.goServices')}</TextLink>}
    >
      {services.length === 0 ? (
        <p className={styles.muted}>{t('dashboard.noServices')}</p>
      ) : (
        <ul className={styles.rows}>
          {services.map((service) => {
            const moving = service.state === 'starting' || service.state === 'stopping';
            // A service on its way down keeps the stop side: a disabled "Başlat" there would
            // read as a bug, not as a state.
            const stopSide = service.state === 'running' || service.state === 'stopping';
            const action = t(stopSide ? 'services.stop' : 'services.start');
            const showVersion = !!service.version && !service.name.includes(service.version);
            return (
              <li key={service.id} className={styles.row}>
                <ServiceTile kind={serviceHue(service.id)} size="sm" />
                <span className={styles.identity}>
                  <strong>{displayName(service)}</strong>
                  {showVersion ? <span className={styles.meta}>{service.version}</span> : null}
                </span>
                <StateLabel state={service.state} />
                <Button
                  className={styles.toggle}
                  size="sm"
                  variant="ghost"
                  aria-label={action}
                  title={action}
                  disabled={!!busy[service.id] || moving}
                  onClick={() => void runServiceAction(service.id, stopSide ? 'stop' : 'start')}
                >
                  <Icon name={stopSide ? 'stop' : 'play'} size={14} />
                </Button>
              </li>
            );
          })}
        </ul>
      )}
    </Card>
  );
}
