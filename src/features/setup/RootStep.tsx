import { useState } from 'react';
import { Button } from '../../components/Button/Button';
import { Field } from '../../components/Field/Field';
import { t } from '../../i18n';
import { toIpcError } from '../../lib/ipc';
import { useSetupStore } from '../../stores/setup';
import styles from './SetupWizard.module.css';

export function RootStep({ onNext }: { onNext: () => void }) {
  const info = useSetupStore((s) => s.info);
  // The wizard's "Geri" chain can reach this step on an app that is already set up (rerun setup →
  // packages → Geri → system → Geri → root). The root exists there and `setup_create_root` only
  // re-validates it, so the button must not promise a creation that is not going to happen.
  const configured = info?.configured === true;
  const chooseRoot = useSetupStore((s) => s.chooseRoot);
  const createRoot = useSetupStore((s) => s.createRoot);
  const [path, setPath] = useState(info?.rootPath ?? info?.defaultRoot ?? '/Applications/StackPort');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const choose = async () => {
    const picked = await chooseRoot().catch(() => null);
    if (picked) setPath(picked.endsWith('/StackPort') ? picked : `${picked}/StackPort`);
  };
  const submit = async () => {
    setBusy(true);
    setError(null);
    try {
      await createRoot(path);
      onNext();
    } catch (e) {
      const err = toIpcError(e);
      setError(err.hint ? `${err.message}. ${err.hint}` : err.message);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div>
      <h1 className={styles.title}>{t('setup.rootTitle')}</h1>
      <p className={styles.description}>{t('setup.rootDescription')}</p>
      <div className={`${styles.folder} ${styles.row}`}>
        <Field
          label={t('setup.rootLabel')}
          htmlFor="root-path"
          error={error ?? undefined}
          layout="stack"
        >
          <input id="root-path" value={path} onChange={(e) => setPath(e.target.value)} spellCheck={false} />
        </Field>
        <Button onClick={() => void choose()}>{t('setup.chooseFolder')}</Button>
      </div>
      <div className={styles.actions}>
        <Button variant="primary" loading={busy} onClick={() => void submit()}>
          {configured ? t('setup.rootContinue') : t('setup.createRoot')}
        </Button>
      </div>
    </div>
  );
}
