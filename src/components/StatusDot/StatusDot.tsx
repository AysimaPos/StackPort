import type { ServiceState } from '../../types';
import styles from './StatusDot.module.css';

export function StatusDot({ state }: { state: ServiceState }) {
  return <span className={`${styles.dot} ${styles[state]}`} aria-hidden="true" />;
}
