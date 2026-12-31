import { Link } from 'react-router';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { Icon } from '../../components/Icon/Icon';
import { TextLink } from '../../components/TextLink/TextLink';
import { t } from '../../i18n';
import { formatDateTime } from '../../lib/format';
import { useDoctorStore } from '../../stores/doctor';
import { reportError } from '../../stores/toasts';
import { inAppLink } from '../doctor/inAppLink';
import styles from './SummaryCards.module.css';

/** Shows the last System Doctor pass. Mounting the dashboard must never start a new pass. */
export function DashboardDoctorCard() {
  const report = useDoctorStore((s) => s.report);
  const loading = useDoctorStore((s) => s.loading);
  const run = useDoctorStore((s) => s.run);
  const issues = report?.findings.filter((finding) => finding.severity !== 'ok').slice(0, 3) ?? [];

  return (
    <Card
      title={t('dashboard.doctor')}
      actions={<TextLink to="/doctor">{t('dashboard.goDoctor')}</TextLink>}
    >
      {report ? (
        <>
          <div className={styles.summary}>
            <p className={styles.counts}>{t('doctor.counts', { ...report.counts })}</p>
            <p className={styles.meta}>
              {t('dashboard.doctorAsOf', { time: formatDateTime(report.checkedAt) })}
            </p>
          </div>
          {issues.length === 0 ? (
            <p className={styles.good}>
              <Icon name="check" size={15} />
              {t('dashboard.doctorAllGood')}
            </p>
          ) : (
            <ul className={styles.issues}>
              {issues.map((finding, index) => {
                const link = inAppLink(finding.link);
                return (
                  <li key={`${finding.id}-${index}`} className={styles.issue}>
                    <span className={`${styles.issueSign} ${styles[finding.severity] ?? ''}`}>
                      <Icon name={finding.severity === 'info' ? 'info' : 'alert'} size={14} />
                    </span>
                    {link ? <Link to={link}>{finding.title}</Link> : <span>{finding.title}</span>}
                  </li>
                );
              })}
            </ul>
          )}
        </>
      ) : (
        <div className={styles.summary}>
          <p className={styles.muted}>{t('dashboard.doctorNever')}</p>
          <Button size="sm" loading={loading} onClick={() => void run().catch(reportError)}>
            {t('doctor.run')}
          </Button>
        </div>
      )}
    </Card>
  );
}
