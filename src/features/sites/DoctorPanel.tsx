import { Badge, type BadgeTone } from '../../components/Badge/Badge';
import { Button } from '../../components/Button/Button';
import { ValidationOutput } from '../../components/ValidationOutput/ValidationOutput';
import { t } from '../../i18n';
import { formatDateTime } from '../../lib/format';
import { toIpcError, type IpcError } from '../../lib/ipc';
import { useToasts } from '../../stores/toasts';
import type { DoctorReport, Finding, SiteCheck, Severity, SiteView } from '../../types';
import styles from './DoctorPanel.module.css';
import { panelId } from './doctorPanelId';

/** Severity is spelled out in the badge's own text as well; the tone only reinforces it. */
const TONE: Record<Severity, BadgeTone> = { ok: 'ok', info: 'info', warn: 'warn', error: 'danger' };

interface DoctorPanelProps {
  view: SiteView;
  /** `null` until the first pass comes back — the panel then shows its empty or running state. */
  report: DoctorReport | null;
  /** A doctor pass or a fix is in flight: every button on the panel stays out of reach. */
  busy: boolean;
  /** Why the last pass did not produce a report. Shown in the panel, not only as a toast. */
  error?: IpcError | null;
  /** The check whose fix is running, and whether it turned into a background job. The page owns
   *  the fix flow (it is the one awaiting the job), so it tells the row what to say. */
  fixing?: { check: SiteCheck; job: boolean } | null;
  onRun: () => void;
  onFix: (check: SiteCheck) => void;
  onClose: () => void;
}

export function DoctorPanel({
  view,
  report,
  busy,
  error = null,
  fixing = null,
  onRun,
  onFix,
  onClose,
}: DoctorPanelProps) {
  const push = useToasts((s) => s.push);
  // `navigator.clipboard` can be missing entirely (an insecure context, a locked-down embedder,
  // an older jsdom), which throws synchronously outside the promise chain — hence try/catch
  // around the whole call, the `ConnectionCard` shape.
  const copy = (value: string) => {
    // A clipboard that is missing or refuses leaves an English `TypeError` behind, which must
    // not reach the user: the title is ours, the technical cause goes in `details`.
    const failed = (e: unknown) =>
      push({ tone: 'danger', title: t('sites.copyFailed'), details: toIpcError(e).message });
    try {
      Promise.resolve(navigator.clipboard.writeText(value))
        .then(() => push({ tone: 'ok', title: t('sites.copied') }))
        .catch(failed);
    } catch (e) {
      failed(e);
    }
  };

  const action = (f: Finding) => {
    if (fixing?.check === f.check) {
      return (
        <span className={styles.running} role="status">
          {fixing.job ? t('sites.doctorJobRunning') : t('sites.doctorFixing')}
        </span>
      );
    }
    // A finding that carries a command is one StackPort cannot repair itself (it would need
    // root): the command is the whole answer, so no fix button is offered next to it.
    if (!f.fixable || f.command !== null) return null;
    return (
      <Button size="sm" disabled={busy} onClick={() => onFix(f.check)}>
        {t('sites.doctorFix')}
      </Button>
    );
  };

  return (
    <section id={panelId(view.site.id)} className={styles.panel} aria-label={t('sites.doctorTitle')}>
      <div className={styles.panelHeader}>
        <div className={styles.panelHeading}>
          <h3 className={styles.panelTitle}>{t('sites.doctorTitle')}</h3>
          <code className={styles.panelDomain}>{view.site.domain}</code>
        </div>
        <div className={styles.panelActions}>
          {report ? <span className={styles.checkedAt}>{formatDateTime(report.checkedAt)}</span> : null}
          <Button size="sm" disabled={busy} onClick={onRun}>
            {t('sites.doctorRun')}
          </Button>
          <Button size="sm" variant="ghost" onClick={onClose}>
            {t('common.close')}
          </Button>
        </div>
      </div>
      {error ? (
        <ValidationOutput
          title={t('common.loadFailed')}
          message={error.message}
          hint={error.hint}
          details={error.details}
        />
      ) : null}
      {report === null ? (
        // Nothing to list yet: either the first pass is still out, or it never ran (the panel was
        // reopened after an error). The description doubles as the invitation to run it.
        error ? null : (
          <p className={styles.hint}>{busy ? t('common.loading') : t('sites.doctorDescription')}</p>
        )
      ) : (
        <ul className={styles.findings}>
          {report.findings.map((f, i) => (
            <li key={`${f.check}-${i}`} className={styles.finding}>
              <Badge tone={TONE[f.severity]}>{t(`sites.severity.${f.severity}`)}</Badge>
              <div className={styles.findingBody}>
                <p className={styles.findingTitle}>{f.title}</p>
                {f.detail ? <p className={styles.hint}>{f.detail}</p> : null}
                {f.command ? (
                  <div className={styles.command}>
                    <p className={styles.findingTitle}>{t('sites.doctorCommandTitle')}</p>
                    <p className={styles.hint}>{t('sites.doctorCommandHint')}</p>
                    <div className={styles.commandRow}>
                      <code className={styles.commandText}>{f.command}</code>
                      <Button
                        size="sm"
                        variant="ghost"
                        aria-label={`${t('sites.copy')}: ${f.title}`}
                        onClick={() => copy(f.command ?? '')}
                      >
                        {t('sites.copy')}
                      </Button>
                    </div>
                  </div>
                ) : null}
              </div>
              <div className={styles.findingAction}>{action(f)}</div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
