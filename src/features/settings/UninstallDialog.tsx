import { useEffect, useState } from 'react';
import { Badge, type BadgeTone } from '../../components/Badge/Badge';
import { Button } from '../../components/Button/Button';
import { Field } from '../../components/Field/Field';
import { Modal } from '../../components/Modal/Modal';
import { ValidationOutput } from '../../components/ValidationOutput/ValidationOutput';
import { t, type MessageKey } from '../../i18n';
import { ipc, toIpcError, type IpcError } from '../../lib/ipc';
import { useSettingsStore } from '../../stores/settings';
import { reportError } from '../../stores/toasts';
import type { StepStatus, UninstallStep } from '../../types';
import styles from './SettingsPage.module.css';

const STATUS: Record<StepStatus, { tone: BadgeTone; label: MessageKey }> = {
  // A skipped step is a success: there was nothing to do, or the user declined a password dialog.
  done: { tone: 'ok', label: 'uninstall.stepDone' },
  skipped: { tone: 'neutral', label: 'uninstall.stepSkipped' },
  failed: { tone: 'danger', label: 'uninstall.stepFailed' },
};

/**
 * The guided uninstall: the plan first, the typed phrase for the irreversible half, then a live
 * checklist fed by the `uninstall:step` events.
 *
 * The phrase is compared here only so the button answers immediately — `uninstall::plan::
 * validate_options` is what actually decides, and it is checked again inside the executor.
 *
 * The run itself lives in `useSettingsStore` (`uninstallRun`), not here: the store subscribes to
 * the events and decides when the run ended, so closing this dialog — or navigating away from the
 * page — can neither lose a step nor arm a second uninstall. While a run is in flight the dialog
 * cannot be dismissed by accident — no Escape, no backdrop, no header button — but "Gizle" hides
 * it deliberately, because a step that blocks (the admin prompt, a mysqld that will not stop)
 * must never leave the window behind an unclosable scrim; the page's banner brings it back. When
 * the run ends, the dialog says what actually happened (controller ruling Q6: a run may report a
 * single `failed` result, or nothing at all, and neither is a success).
 */
export function UninstallDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const run = useSettingsStore((s) => s.uninstallRun);
  const results = useSettingsStore((s) => s.uninstallResults);
  const rootPath = useSettingsStore((s) => s.view?.rootPath ?? null);
  const [keepWww, setKeepWww] = useState(true);
  const [confirmation, setConfirmation] = useState('');
  const [plan, setPlan] = useState<UninstallStep[] | null>(null);
  const [planError, setPlanError] = useState<IpcError | null>(null);

  const started = run !== null;
  const inFlight = run !== null && !run.finished;

  // The plan is read-only and depends on `keepWww` alone (the root step's text changes with it),
  // so the phrase is never sent while it is still being typed. A run that is already going keeps
  // the plan it started with — re-fetching would replace the checklist's own rows.
  useEffect(() => {
    if (!open || started) return undefined;
    let cancelled = false;
    setPlan(null);
    setPlanError(null);
    void useSettingsStore
      .getState()
      .uninstallPlan({ keepWww, confirmation: '' })
      .then((steps) => {
        if (!cancelled) setPlan(steps);
      })
      .catch((e) => {
        if (!cancelled) setPlanError(toIpcError(e));
        reportError(e);
      });
    return () => {
      cancelled = true;
    };
  }, [open, keepWww, started]);

  // A closed dialog forgets what was typed into it; the run itself is the store's business.
  useEffect(() => {
    if (open) return;
    setKeepWww(true);
    setConfirmation('');
  }, [open]);

  const phrase = t('uninstall.confirmPhrase');
  const ready = keepWww || confirmation.trim() === phrase;
  const failed = run?.finished === true && run.failed;
  const succeeded = run?.finished === true && !run.failed;

  const start = async () => {
    try {
      await useSettingsStore.getState().uninstall({ keepWww, confirmation });
    } catch (e) {
      reportError(e);
    }
  };

  /** Closing a finished run forgets it, so the next open starts from a fresh plan. */
  const close = () => {
    if (inFlight) return;
    if (started) useSettingsStore.getState().dismissUninstallRun();
    onClose();
  };

  // The plan is what the rows are drawn from; a dialog that opens onto a run already in progress
  // has none (it is never re-fetched mid-run), so every result renders through `extra` instead,
  // under the backend's own step titles. Nothing is lost either way.
  const rows = plan ?? [];
  const extra = results.filter((r) => !rows.some((s) => s.id === r.id));
  const failures = results.filter((r) => r.status === 'failed');
  // Whether the folder is still there is a different question from whether the run went well, and
  // only the `RemoveRoot` **result** answers it — exactly what `uninstall::run::root_removed`
  // reads. `run.failed` is the whole run's verdict (any failed step, or a job that did not end in
  // `succeeded`), so a login item that would not go must not send the user hunting for a folder
  // that is already gone.
  const rootRemoved = results.some((r) => r.id === 'removeRoot' && r.status === 'done');

  const actions = inFlight ? (
    // The one control mid-run: it closes the dialog without touching the run, and doubles as the
    // focusable element the trap needs.
    <Button variant="ghost" onClick={onClose}>
      {t('settings.uninstallHide')}
    </Button>
  ) : succeeded ? (
    // The header's button is the single "Kapat"; this row carries the one action left to take.
    <Button variant="primary" onClick={() => void ipc.appQuit().catch(reportError)}>
      {t('uninstall.quit')}
    </Button>
  ) : failed ? null : (
    <>
      <Button variant="ghost" onClick={close}>
        {t('common.cancel')}
      </Button>
      <Button variant="danger" disabled={!ready || !plan} onClick={() => void start()}>
        {t('uninstall.start')}
      </Button>
    </>
  );

  return (
    <Modal open={open} title={t('uninstall.title')} onClose={close} dismissable={!inFlight} actions={actions}>
      <p className={styles.hint}>{t('uninstall.body')}</p>
      {planError ? (
        <ValidationOutput
          title={t('common.loadFailed')}
          message={planError.message}
          hint={planError.hint}
          details={planError.details}
        />
      ) : null}
      {!plan && !planError && !started ? <p className={styles.hint}>{t('common.loading')}</p> : null}
      <ol className={styles.checklist}>
        {rows.map((step) => {
          const result = results.find((r) => r.id === step.id);
          const status = result ? STATUS[result.status] : null;
          return (
            <li key={step.id} className={styles.row}>
              <span className={styles.rowName}>{step.title}</span>
              {status ? <Badge tone={status.tone}>{t(status.label)}</Badge> : null}
              {step.needsAdmin && !result ? <Badge tone="warn">{t('uninstall.needsAdmin')}</Badge> : null}
              <span className={styles.detail}>{result ? result.message : step.detail}</span>
            </li>
          );
        })}
        {extra.map((result) => (
          <li key={result.id} className={styles.row}>
            <span className={styles.rowName}>{result.title}</span>
            <Badge tone={STATUS[result.status].tone}>{t(STATUS[result.status].label)}</Badge>
            <span className={styles.detail}>{result.message}</span>
          </li>
        ))}
      </ol>
      {failed ? (
        // The two halves `uninstall::run::final_note` logs, in the place the user is looking: the
        // `.app` always, and the folder only when `RemoveRoot` did not finish — its pointer file
        // is deliberately left behind in that case, so the root is still known.
        <>
          <ValidationOutput
            title={t('settings.uninstallFailed')}
            details={failures.map((r) => `${r.title}: ${r.message}`).join('\n') || undefined}
          />
          <p className={styles.hint}>{t('uninstall.finalNote')}</p>
          {!rootRemoved && rootPath ? (
            <p className={styles.hint}>{t('settings.uninstallRemoveRootHint', { root: rootPath })}</p>
          ) : null}
        </>
      ) : null}
      {succeeded ? (
        <>
          <p className={styles.rowName}>{t('uninstall.finished')}</p>
          <p className={styles.hint}>{t('uninstall.finalNote')}</p>
        </>
      ) : null}
      {inFlight ? <p className={styles.hint}>{t('uninstall.running')}</p> : null}
      {!started ? (
        <>
          <label className={styles.check}>
            <input type="checkbox" checked={keepWww} onChange={(e) => setKeepWww(e.target.checked)} />
            {t('uninstall.keepWww')}
          </label>
          <p className={styles.hint}>{t('uninstall.keepWwwHint')}</p>
          {!keepWww ? (
            <Field label={t('uninstall.confirmLabel', { phrase })} htmlFor="uninstall-confirmation">
              <input
                id="uninstall-confirmation"
                className={styles.input}
                autoComplete="off"
                value={confirmation}
                onChange={(e) => setConfirmation(e.target.value)}
              />
            </Field>
          ) : null}
        </>
      ) : null}
    </Modal>
  );
}
