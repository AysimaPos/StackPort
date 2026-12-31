import type { ReactNode } from 'react';
import { Icon, type IconName } from '../Icon/Icon';
import styles from './Banner.module.css';

export type BannerTone = 'info' | 'ok' | 'warn' | 'danger';

const toneIcons: Record<BannerTone, IconName> = {
  info: 'info',
  ok: 'check',
  warn: 'alert',
  danger: 'alert',
};

interface BannerProps {
  tone: BannerTone;
  title?: string;
  children: ReactNode;
  /** Optional trailing control, e.g. a Button. */
  action?: ReactNode;
}

export function Banner({ tone, title, children, action }: BannerProps) {
  return (
    <div
      className={`${styles.banner} ${styles[tone]}`}
      role={tone === 'warn' || tone === 'danger' ? 'alert' : 'status'}
    >
      <Icon name={toneIcons[tone]} size={18} className={styles.icon} />
      <div className={styles.body}>
        {title ? <p className={styles.title}>{title}</p> : null}
        <div className={styles.text}>{children}</div>
      </div>
      {action ? <div className={styles.action}>{action}</div> : null}
    </div>
  );
}
