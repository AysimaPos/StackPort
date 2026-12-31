import { useState, type FormEvent } from 'react';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { Field } from '../../components/Field/Field';
import { ValidationOutput } from '../../components/ValidationOutput/ValidationOutput';
import { t } from '../../i18n';
import type { IpcError } from '../../lib/ipc';
import { askUser } from '../../stores/confirm';
import styles from './MysqlPage.module.css';

interface PasswordCardProps {
  /** The reset form only makes sense while mysqld is not running (it starts its own one-time
   *  instance); while running, a hint explains why the form is hidden instead. */
  canReset: boolean;
  saving: boolean;
  /** Kept as two separate values (one per form) rather than one shared error: a failed change
   *  attempt has nothing to do with the reset form below it, and must not linger there or get
   *  shown next to the wrong fields once the user moves to the other form. */
  changeError: IpcError | null;
  resetError: IpcError | null;
  onChangePassword: (current: string, next: string) => Promise<boolean>;
  onResetPassword: (next: string) => Promise<boolean>;
  onClearChangeError: () => void;
  onClearResetError: () => void;
}

const emptyChange = { current: '', next: '', confirm: '' };
const emptyReset = { next: '', confirm: '' };

/** Mirrors `commands::mysql::passwords::validate_new_password`, counted in characters the way
 *  `chars().count()` counts them. An empty password stays allowed — that is "no password", which
 *  is what a freshly initialised datadir already has — but anything shorter than this cannot be
 *  redacted out of the server's own error output, so it is refused at the door on both sides. */
const MIN_PASSWORD = 6;
const tooShort = (password: string) => password.length > 0 && [...password].length < MIN_PASSWORD;

export function PasswordCard({
  canReset,
  saving,
  changeError,
  resetError,
  onChangePassword,
  onResetPassword,
  onClearChangeError,
  onClearResetError,
}: PasswordCardProps) {
  const [change, setChange] = useState(emptyChange);
  const [changeMismatch, setChangeMismatch] = useState(false);
  const [changeShort, setChangeShort] = useState(false);
  const [reset, setReset] = useState(emptyReset);
  const [resetMismatch, setResetMismatch] = useState(false);
  const [resetShort, setResetShort] = useState(false);

  // A server-side rejection stays on screen only until the user starts correcting the form that
  // produced it — not just until the next successful submit.
  const editChange = (patch: Partial<typeof change>) => {
    setChange((c) => ({ ...c, ...patch }));
    onClearChangeError();
  };
  const editReset = (patch: Partial<typeof reset>) => {
    setReset((r) => ({ ...r, ...patch }));
    onClearResetError();
  };

  const submitChange = async (e: FormEvent) => {
    e.preventDefault();
    if (change.next !== change.confirm) {
      setChangeMismatch(true);
      return;
    }
    setChangeMismatch(false);
    setChangeShort(tooShort(change.next));
    if (tooShort(change.next)) return;
    const agreed = await askUser({
      title: t('mysql.changeConfirm'),
      body: t('mysql.changeConfirmBody'),
      action: t('mysql.changePassword'),
    });
    if (agreed && (await onChangePassword(change.current, change.next))) setChange(emptyChange);
  };

  const submitReset = async (e: FormEvent) => {
    e.preventDefault();
    if (reset.next !== reset.confirm) {
      setResetMismatch(true);
      return;
    }
    setResetMismatch(false);
    setResetShort(tooShort(reset.next));
    if (tooShort(reset.next)) return;
    const agreed = await askUser({
      title: t('mysql.resetConfirm'),
      body: t('mysql.resetConfirmBody'),
      action: t('mysql.resetPassword'),
      danger: true,
    });
    if (agreed && (await onResetPassword(reset.next))) setReset(emptyReset);
  };

  return (
    <Card title={t('mysql.passwordTitle')}>
      {/* `noValidate`: with `minLength` alone, WebKit refuses to fire `submit` on a short value
          and shows its own OS-language bubble, so `mysql.passwordTooShort` would never be
          reached. The attribute stays for assistive technology; the check is ours. */}
      <form
        className={styles.form}
        noValidate
        onSubmit={(e) => void submitChange(e)}
        aria-label={t('mysql.changePassword')}
      >
        {changeError ? (
          <ValidationOutput
            title={t('mysql.passwordFailed')}
            message={changeError.message}
            hint={changeError.hint}
            details={changeError.details}
          />
        ) : null}
        <Field label={t('mysql.currentPassword')} htmlFor="mysql-currentPassword">
          <input
            id="mysql-currentPassword"
            type="password"
            className={styles.input}
            value={change.current}
            onChange={(e) => editChange({ current: e.target.value })}
          />
        </Field>
        <Field
          label={t('mysql.newPassword')}
          htmlFor="mysql-newPassword"
          error={changeShort ? t('mysql.passwordTooShort') : undefined}
        >
          <input
            id="mysql-newPassword"
            type="password"
            className={styles.input}
            minLength={MIN_PASSWORD}
            value={change.next}
            onChange={(e) => editChange({ next: e.target.value })}
          />
        </Field>
        <Field
          label={t('mysql.confirmPassword')}
          htmlFor="mysql-confirmPassword"
          error={changeMismatch ? t('mysql.passwordMismatch') : undefined}
        >
          <input
            id="mysql-confirmPassword"
            type="password"
            className={styles.input}
            value={change.confirm}
            onChange={(e) => editChange({ confirm: e.target.value })}
          />
        </Field>
        <div className={styles.actions}>
          <Button type="submit" variant="primary" disabled={saving}>
            {t('mysql.changePassword')}
          </Button>
        </div>
      </form>
      <div className={styles.resetSection}>
        <h3 className={styles.subTitle}>{t('mysql.resetTitle')}</h3>
        <p className={styles.hint}>{t('mysql.resetHint')}</p>
        {resetError ? (
          <ValidationOutput
            title={t('mysql.passwordFailed')}
            message={resetError.message}
            hint={resetError.hint}
            details={resetError.details}
          />
        ) : null}
        {canReset ? (
          <form
            className={styles.form}
            noValidate
            onSubmit={(e) => void submitReset(e)}
            aria-label={t('mysql.resetPassword')}
          >
            <Field
              label={t('mysql.newPassword')}
              htmlFor="mysql-resetNewPassword"
              error={resetShort ? t('mysql.passwordTooShort') : undefined}
            >
              <input
                id="mysql-resetNewPassword"
                type="password"
                className={styles.input}
                minLength={MIN_PASSWORD}
                value={reset.next}
                onChange={(e) => editReset({ next: e.target.value })}
              />
            </Field>
            <Field
              label={t('mysql.confirmPassword')}
              htmlFor="mysql-resetConfirmPassword"
              error={resetMismatch ? t('mysql.passwordMismatch') : undefined}
            >
              <input
                id="mysql-resetConfirmPassword"
                type="password"
                className={styles.input}
                value={reset.confirm}
                onChange={(e) => editReset({ confirm: e.target.value })}
              />
            </Field>
            <div className={styles.actions}>
              <Button type="submit" variant="danger" disabled={saving}>
                {t('mysql.resetPassword')}
              </Button>
            </div>
          </form>
        ) : (
          <p className={styles.hint}>{t('mysql.resetNeedsStopped')}</p>
        )}
      </div>
    </Card>
  );
}
