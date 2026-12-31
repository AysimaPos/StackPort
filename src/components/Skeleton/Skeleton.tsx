import styles from './Skeleton.module.css';

/** Shimmer placeholder. It carries no content: sizing comes from a consumer className. */
export function Skeleton({ className, circle }: { className?: string; circle?: boolean }) {
  const classes = [styles.skeleton, circle ? styles.circle : null, className]
    .filter(Boolean)
    .join(' ');
  return <span className={classes} aria-hidden="true" />;
}
