import { useCallback, useState } from 'react';
import { Button } from '../../components/Button/Button';
import { EmptyState } from '../../components/EmptyState/EmptyState';
import { Modal } from '../../components/Modal/Modal';
import { PageHeader } from '../../components/PageHeader/PageHeader';
import { ValidationOutput } from '../../components/ValidationOutput/ValidationOutput';
import { t } from '../../i18n';
import { formatDateTime } from '../../lib/format';
import { toIpcError, type IpcError } from '../../lib/ipc';
import { useDoctorStore } from '../../stores/doctor';
import { reportError, useToasts } from '../../stores/toasts';
import type { FixId, SystemDoctorFinding } from '../../types';
import { FindingRow } from './FindingRow';
import styles from './DoctorPage.module.css';

export function DoctorPage() {
  const report = useDoctorStore((s) => s.report);
  const loading = useDoctorStore((s) => s.loading);
  const fixing = useDoctorStore((s) => s.fixing);
  const { run, fix } = useDoctorStore.getState();
  const push = useToasts((s) => s.push);
  const [error, setError] = useState<IpcError | null>(null);
  /** The finding whose fix is waiting for a yes, or `null` while nothing is being asked. */
  const [confirming, setConfirming] = useState<SystemDoctorFinding | null>(null);

  // Deliberately not started on mount: every check shells out (`lsof`, `security`, `defaults`,
  // `pgrep`, and Homebrew when it is installed), so the pass is the user's decision — the same
  // reason the Dashboard card only ever shows the last report.
  const runChecks = useCallback((): Promise<void> => {
    setError(null);
    return run().catch((e) => setError(toIpcError(e)));
  }, [run]);

  const runFix = (id: FixId, key: string | null) => {
    // A landed fix answers a fresh report, which also settles whatever the last failed re-scan
    // complained about: keeping that banner would claim a failure the page no longer has.
    void fix(id, key).then(
      () => setError(null),
      (e) => {
        // A declined password dialog is a warn toast, never a red one; the previous report stays.
        reportError(e);
        // The machine moved on between the scan and the click (a process that exited, a pid that
        // was recycled): the report on screen no longer describes anything, so re-scan at once.
        if (toIpcError(e).kind === 'conflict') void runChecks();
      },
    );
  };

  /**
   * Every repair but one can simply be run again if it was a mistake. `stopProcess` cannot: it
   * SIGTERMs a live pid, so it is the only fix that asks first — and the question shows the
   * backend's own sentence, which already names the pid and the binary.
   */
  const requestFix = (finding: SystemDoctorFinding) => {
    if (!finding.fix) return;
    if (finding.fix === 'stopProcess') {
      setConfirming(finding);
      return;
    }
    runFix(finding.fix, finding.key);
  };

  const copy = (value: string) => {
    // `navigator.clipboard` can be missing entirely (an insecure context, an older jsdom), which
    // throws synchronously outside the promise chain — hence try/catch around the whole call.
    // A clipboard that refuses fails silently: there is nothing the user could do about it.
    try {
      void Promise.resolve(navigator.clipboard.writeText(value))
        .then(() => push({ tone: 'ok', title: t('doctor.copied') }))
        .catch(() => undefined);
    } catch {
      /* no clipboard: the command is on screen and can be selected by hand */
    }
  };

  // `allGood` is the backend's own "nothing to report" row and always comes first; it reads as a
  // state, not as a list entry. Everything else keeps the order the backend chose.
  const good = report?.findings.find((f) => f.id === 'allGood') ?? null;
  const rows = report?.findings.filter((f) => f.id !== 'allGood') ?? [];

  return (
    <div className={styles.page}>
      <PageHeader
        title={t('doctor.title')}
        description={t('doctor.description')}
        actions={
          report ? (
            <Button
              loading={loading}
              disabled={fixing !== null}
              onClick={() => void runChecks()}
            >
              {loading ? t('doctor.running') : t('doctor.run')}
            </Button>
          ) : undefined
        }
      />
      {/* A failed re-scan is shown above the report it could not replace, never in its place. */}
      {error ? (
        <ValidationOutput
          title={t('common.loadFailed')}
          message={error.message}
          hint={error.hint}
          details={error.details}
        />
      ) : null}
      {report ? (
        <>
          <div className={styles.summary}>
            <p className={styles.counts}>{t('doctor.counts', { ...report.counts })}</p>
            <p className={styles.checkedAt}>
              {t('doctor.lastRun', { time: formatDateTime(report.checkedAt) })}
            </p>
          </div>
          {good ? <EmptyState title={t('doctor.allGood')} body={good.detail} /> : null}
          {rows.length > 0 ? (
            <ul className={styles.findings} aria-label={t('doctor.title')}>
              {rows.map((finding, i) => (
                <li key={`${finding.id}-${i}`}>
                  <FindingRow finding={finding} fixing={fixing} onFix={requestFix} onCopy={copy} />
                </li>
              ))}
            </ul>
          ) : null}
        </>
      ) : error ? (
        <div className={styles.actions}>
          <Button onClick={() => void runChecks()}>{t('common.retry')}</Button>
        </div>
      ) : loading ? (
        <p className={styles.hint}>{t('doctor.running')}</p>
      ) : (
        <EmptyState
          title={t('doctor.never')}
          action={
            <Button variant="primary" onClick={() => void runChecks()}>
              {t('doctor.run')}
            </Button>
          }
        />
      )}
      <Modal
        open={confirming !== null}
        title={t('doctor.stopTitle')}
        onClose={() => setConfirming(null)}
        actions={
          <>
            <Button onClick={() => setConfirming(null)}>{t('common.cancel')}</Button>
            <Button
              variant="danger"
              onClick={() => {
                const finding = confirming;
                setConfirming(null);
                if (finding?.fix) runFix(finding.fix, finding.key);
              }}
            >
              {t('doctor.stopConfirm')}
            </Button>
          </>
        }
      >
        <p className={styles.findingTitle}>{confirming?.title}</p>
        <p className={styles.hint}>{confirming?.detail}</p>
      </Modal>
    </div>
  );
}
