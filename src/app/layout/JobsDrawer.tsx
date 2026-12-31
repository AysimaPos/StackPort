import { Badge, type BadgeTone } from '../../components/Badge/Badge';
import { Button } from '../../components/Button/Button';
import { ProgressBar } from '../../components/ProgressBar/ProgressBar';
import { t } from '../../i18n';
import { useJobsStore } from '../../stores/jobs';
import { isJobFinished, type JobStatus } from '../../types';
import styles from './JobsDrawer.module.css';

const tone: Record<JobStatus, BadgeTone> = {
  queued: 'neutral',
  running: 'info',
  succeeded: 'ok',
  failed: 'danger',
  cancelled: 'warn',
};
const label: Record<JobStatus, () => string> = {
  queued: () => t('jobs.queued'),
  running: () => t('jobs.running'),
  succeeded: () => t('jobs.succeeded'),
  failed: () => t('jobs.failed'),
  cancelled: () => t('jobs.cancelled'),
};

export function JobsDrawer({ open, onClose }: { open: boolean; onClose: () => void }) {
  const order = useJobsStore((s) => s.order);
  const jobs = useJobsStore((s) => s.jobs);
  const cancel = useJobsStore((s) => s.cancel);
  if (!open) return null;
  return (
    <aside className={styles.drawer} aria-label={t('jobs.title')}>
      <header className={styles.header}>
        <h2>{t('jobs.title')}</h2>
        <Button variant="ghost" size="sm" onClick={onClose}>
          {t('common.close')}
        </Button>
      </header>
      {order.length === 0 ? <p className={styles.empty}>{t('jobs.empty')}</p> : null}
      <ul className={styles.list}>
        {order.map((id) => {
          const job = jobs[id];
          if (!job) return null;
          return (
            <li key={id} className={styles.item}>
              <div className={styles.row}>
                <span className={styles.title}>{job.title}</span>
                <Badge tone={tone[job.status]}>{label[job.status]()}</Badge>
              </div>
              {!isJobFinished(job.status) ? <ProgressBar value={job.progress} label={job.title} /> : null}
              {job.message ? <p className={styles.message}>{job.message}</p> : null}
              {job.error?.hint ? (
                <p className={styles.message}>
                  {t('error.hint')}: {job.error.hint}
                </p>
              ) : null}
              {job.error?.details ? <pre className={styles.details}>{job.error.details}</pre> : null}
              {job.log.length > 0 ? <pre className={styles.log}>{job.log.slice(-8).join('\n')}</pre> : null}
              {!isJobFinished(job.status) ? (
                <Button size="sm" variant="ghost" onClick={() => void cancel(id)}>
                  {t('common.cancel')}
                </Button>
              ) : null}
            </li>
          );
        })}
      </ul>
    </aside>
  );
}
