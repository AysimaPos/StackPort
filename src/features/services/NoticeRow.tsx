import type { ReactNode } from 'react';
import { ProgressBar } from '../../components/ProgressBar/ProgressBar';
import { serviceHue } from '../../components/ServiceTile/serviceHue';
import { ServiceTile } from '../../components/ServiceTile/ServiceTile';
import { useJobsStore } from '../../stores/jobs';
import { usePackagesStore } from '../../stores/packages';
import styles from './NoticeCard.module.css';

interface NoticeRowProps {
  packageId: string;
  /** The version the row offers; its progress is shown while it is being installed. */
  version: string;
  name: string;
  detail: string;
  note?: string;
  /** Names the progress bar. */
  progressLabel: string;
  /** `busy`: something of this package is being installed. `running`: this very version is. */
  actions: (state: { busy: boolean; running: boolean }) => ReactNode;
}

/** One line of the cards above the services: what there is, how far it has come, what to do. */
export function NoticeRow({ packageId, version, name, detail, note, progressLabel, actions }: NoticeRowProps) {
  const current = usePackagesStore((s) => s.working[packageId]);
  const running = current?.version === version;
  const jobId = running ? current.jobId : null;
  const job = useJobsStore((s) => (jobId ? s.jobs[jobId] : undefined));
  return (
    <li className={styles.row}>
      <ServiceTile kind={serviceHue(packageId)} />
      <div className={styles.text}>
        <span className={styles.name}>{name}</span>
        <span className={styles.versions}>{detail}</span>
        {note ? <span className={styles.note}>{note}</span> : null}
        {job ? (
          <div className={styles.progress}>
            <ProgressBar value={job.progress} label={progressLabel} />
            <span className={styles.message}>{job.message}</span>
          </div>
        ) : null}
      </div>
      <div className={styles.actions}>{actions({ busy: !!current, running })}</div>
    </li>
  );
}
