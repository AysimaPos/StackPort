import { useNavigate } from 'react-router';
import { Badge, type BadgeTone } from '../../components/Badge/Badge';
import { Button } from '../../components/Button/Button';
import { t } from '../../i18n';
import type { FixId, Severity, SystemDoctorFinding } from '../../types';
import styles from './DoctorPage.module.css';
import { inAppLink } from './inAppLink';

/** Severity is spelled out in the badge's own text as well; the tone only reinforces it. The
 *  words are Plan 05's `sites.severity.*` — one `Severity` type, one set of words. */
const TONE: Record<Severity, BadgeTone> = { ok: 'ok', info: 'info', warn: 'warn', error: 'danger' };

interface FindingRowProps {
  finding: SystemDoctorFinding;
  /** The fix running right now **with its subject**, or null. Two orphan processes share
   *  `stopProcess` and differ only by `key`, so the id alone cannot name the running row. */
  fixing: { fix: FixId; key: string | null } | null;
  /** The whole finding, because the page may have to ask about it before it acts. */
  onFix: (finding: SystemDoctorFinding) => void;
  /** The page owns the clipboard (and its toast); the row only says what to copy. */
  onCopy: (value: string) => void;
}

export function FindingRow({ finding, fixing, onFix, onCopy }: FindingRowProps) {
  const navigate = useNavigate();
  const fix = finding.fix;
  const command = finding.command;
  const link = inAppLink(finding.link);
  const mine = fixing !== null && fixing.fix === fix && fixing.key === finding.key;

  return (
    <div className={styles.finding}>
      <Badge tone={TONE[finding.severity]}>{t(`sites.severity.${finding.severity}`)}</Badge>
      <div className={styles.findingBody}>
        <p className={styles.findingTitle}>{finding.title}</p>
        {finding.detail ? <p className={styles.hint}>{finding.detail}</p> : null}
        {command ? (
          <div className={styles.command}>
            <p className={styles.commandTitle}>{t('doctor.commandTitle')}</p>
            <p className={styles.hint}>{t('doctor.commandHint')}</p>
            <div className={styles.commandRow}>
              <code className={styles.commandText}>{command}</code>
              <Button
                size="sm"
                variant="ghost"
                aria-label={`${t('doctor.copy')}: ${finding.title}`}
                onClick={() => onCopy(command)}
              >
                {t('doctor.copy')}
              </Button>
            </div>
          </div>
        ) : null}
      </div>
      <div className={styles.findingActions}>
        {fix ? (
          <>
            {/* One fix at a time: the row that started it says so, every other row waits. */}
            <Button
              size="sm"
              variant="tinted"
              loading={mine}
              disabled={fixing !== null}
              onClick={() => onFix(finding)}
            >
              {mine ? t('doctor.fixing') : t('doctor.fix')}
            </Button>
            {finding.needsAdmin ? <span className={styles.admin}>{t('doctor.needsAdmin')}</span> : null}
          </>
        ) : null}
        {link ? (
          <Button size="sm" variant="ghost" onClick={() => navigate(link)}>
            {t('doctor.open')}
          </Button>
        ) : null}
      </div>
    </div>
  );
}
