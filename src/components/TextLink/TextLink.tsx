import { Link } from 'react-router';
import { Icon } from '../Icon/Icon';
import styles from './TextLink.module.css';

/** The quiet way from a summary to the page it summarises. */
export function TextLink({ to, children }: { to: string; children: string }) {
  return (
    <Link className={styles.link} to={to}>
      {children}
      <Icon name="chevron-right" size={13} />
    </Link>
  );
}
