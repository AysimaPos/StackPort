import type { ReactNode } from 'react';
import { t } from '../../i18n';
import type { ServiceState } from '../../types';
import { StatusDot } from '../StatusDot/StatusDot';
import styles from './StateLabel.module.css';

/** A service's state as sign and word. `children` replaces the word, e.g. "Başlatılıyor…". */
export function StateLabel({ state, children }: { state: ServiceState; children?: ReactNode }) {
  return (
    <span className={`${styles.label} ${styles[state] ?? ''}`}>
      <StatusDot state={state} />
      {children ?? t(`services.state.${state}`)}
    </span>
  );
}
