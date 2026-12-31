/** Mirrors `uninstall::plan::StepId`. `stopServices` is always planned and always runs first. */
export type UninstallStepId =
  | 'stopServices'
  | 'removeResolvers'
  | 'untrustCa'
  | 'removeFirefoxPolicy'
  | 'disableLoginItem'
  | 'removePathBlock'
  | 'removeAppSupport'
  | 'removeAppLogs'
  | 'removeRoot';

export interface UninstallStep {
  id: UninstallStepId;
  title: string;
  /** Exactly what this step will touch — paths, TLDs, service names. */
  detail: string;
  /** macOS will show a password dialog for this step. */
  needsAdmin: boolean;
  /** Advisory only: a failure is recorded and the uninstall carries on. */
  optional: boolean;
}

export interface UninstallOptions {
  /** Keep `www/` — the user's own projects. Default: yes. */
  keepWww: boolean;
  /** Must be the `uninstall.confirmPhrase` literal when `keepWww` is false. */
  confirmation: string;
}

/** `skipped` is a success: there was nothing to do, or the user declined a password dialog. */
export type StepStatus = 'done' | 'skipped' | 'failed';

/**
 * One line of the live checklist, delivered by the `uninstall:step` event.
 *
 * Controller ruling Q6: a run may end with a single `failed` result (the root did not match what
 * the dialog approved) instead of one result per planned step, so nothing may assume there is a
 * result for every step of the plan.
 */
export interface StepResult {
  id: UninstallStepId;
  title: string;
  status: StepStatus;
  message: string;
}
