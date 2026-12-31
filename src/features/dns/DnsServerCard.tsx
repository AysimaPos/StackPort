import { Card } from '../../components/Card/Card';
import { StateLabel } from '../../components/StateLabel/StateLabel';
import { t } from '../../i18n';
import type { ServiceStatus } from '../../types';
import styles from './DnsPage.module.css';

interface DnsServerCardProps {
  service: ServiceStatus;
  port: number;
}

/** State facts only; the start/stop/restart controls live in the page header. */
export function DnsServerCard({ service, port }: DnsServerCardProps) {
  return (
    <Card title={t('dns.serverTitle')} actions={<StateLabel state={service.state} />}>
      <dl className={styles.facts}>
        <dt>{t('dns.endpoint')}</dt>
        <dd>{`127.0.0.1:${port}`}</dd>
      </dl>
    </Card>
  );
}
