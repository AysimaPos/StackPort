import { useEffect, useRef, useState } from 'react';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { ValidationOutput } from '../../components/ValidationOutput/ValidationOutput';
import { t } from '../../i18n';
import type { IpcError } from '../../lib/ipc';
import type { EnvChange } from '../../types';
import styles from './DoctorPanel.module.css';

/** What a value is replaced with while it is hidden. Not a translation — the same eight dots in
 *  every language, and short enough that the row does not change width when it is revealed. */
const MASK = '••••••••';

/** `DB_PASSWORD` carries StackPort's real MySQL root password and `APP_KEY` the application's
 *  secret: those belong on screen only when the user asks for them, never in a log or a toast. */
const SECRET = /(^|_)(PASSWORD|SECRET|KEY|TOKEN)(_|$)/i;

interface EnvHelperCardProps {
  siteId: string;
  /** `null` while the preview is still out; `[]` means the file already matches. */
  changes: EnvChange[] | null;
  /** An apply is in flight. */
  busy: boolean;
  /** Why there is no preview — an `.env` Laravel cannot load, most of the time. */
  error?: IpcError | null;
  onPreview: () => void;
  onApply: () => void;
}

export function EnvHelperCard({
  siteId,
  changes,
  busy,
  error = null,
  onPreview,
  onApply,
}: EnvHelperCardProps) {
  const [shown, setShown] = useState<Record<string, boolean>>({});
  // The preview belongs to the card being opened, and asking for it again on every render would
  // loop through the page's state. The ref pins it to one call per site.
  const previewed = useRef<string | null>(null);
  useEffect(() => {
    if (previewed.current === siteId) return;
    previewed.current = siteId;
    onPreview();
  }, [siteId, onPreview]);

  const value = (key: string, raw: string | null): string => {
    if (raw === null) return t('sites.envMissing');
    // An empty value is a real answer here — StackPort's own MySQL root password may be empty —
    // and a blank cell would read as a rendering bug rather than as "this line becomes empty".
    if (raw === '') return t('sites.envEmpty');
    return SECRET.test(key) && !shown[key] ? MASK : raw;
  };

  const row = (change: EnvChange) => {
    const secret = SECRET.test(change.key);
    const open = shown[change.key] === true;
    return (
      <li key={change.key} className={styles.envRow}>
        <code className={styles.envKey}>{change.key}</code>
        <div className={styles.envValues}>
          <span className={styles.envLabel}>{t('sites.envFrom')}</span>
          <code className={styles.envValue}>{value(change.key, change.from)}</code>
          <span className={styles.envLabel}>{t('sites.envTo')}</span>
          <code className={styles.envValue}>{value(change.key, change.to)}</code>
        </div>
        {secret ? (
          // A toggle button keeps one name and reports its state through `aria-pressed`; a name
          // that flips with the state would be read out twice ("Gizle … pressed").
          <Button
            size="sm"
            variant="ghost"
            aria-pressed={open}
            aria-label={`${t('sites.envShow')}: ${change.key}`}
            onClick={() => setShown((s) => ({ ...s, [change.key]: !open }))}
          >
            {t('sites.envShow')}
          </Button>
        ) : null}
      </li>
    );
  };

  return (
    <Card title={t('sites.envTitle')} className={styles.envCard} description={t('sites.envDescription')}>
      {error ? (
        <>
          <ValidationOutput
            title={t('common.loadFailed')}
            message={error.message}
            hint={error.hint}
            details={error.details}
          />
          <div className={styles.envActions}>
            <Button size="sm" onClick={onPreview}>
              {t('common.retry')}
            </Button>
          </div>
        </>
      ) : changes === null ? (
        <p className={styles.hint}>{t('common.loading')}</p>
      ) : changes.length === 0 ? (
        <p className={styles.hint}>{t('sites.envNoChanges')}</p>
      ) : (
        <>
          <ul className={styles.envRows}>{changes.map(row)}</ul>
          <div className={styles.envActions}>
            <Button variant="primary" loading={busy} onClick={onApply}>
              {t('sites.envApply')}
            </Button>
          </div>
        </>
      )}
    </Card>
  );
}
