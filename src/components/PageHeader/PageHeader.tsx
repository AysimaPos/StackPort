import type { ReactNode } from 'react';
import type { ServiceHue } from '../ServiceTile/serviceHue';
import { ServiceTile } from '../ServiceTile/ServiceTile';
import styles from './PageHeader.module.css';

interface PageHeaderProps {
  title: string;
  description?: string;
  actions?: ReactNode;
  /** The service the page is about; its tile stands beside the title. */
  service?: ServiceHue;
}

export function PageHeader({ title, description, actions, service }: PageHeaderProps) {
  return (
    <header className={styles.header}>
      <div className={styles.identity}>
        {service ? <ServiceTile kind={service} size="lg" /> : null}
        <div className={styles.copy}>
          <h1 className={styles.title}>{title}</h1>
          {description ? <p className={styles.description}>{description}</p> : null}
        </div>
      </div>
      {actions ? <div className={styles.actions}>{actions}</div> : null}
    </header>
  );
}
