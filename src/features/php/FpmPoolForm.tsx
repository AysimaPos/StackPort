import { useRef, useState, type FormEvent } from 'react';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { Field } from '../../components/Field/Field';
import { t } from '../../i18n';
import { useDirtyGuard } from '../../stores/dirty';
import type { FpmPoolSettings, FpmProcessManager } from '../../types';
import styles from './PhpPage.module.css';

interface FpmPoolFormProps {
  pool: FpmPoolSettings;
  saving: boolean;
  onSave: (pool: FpmPoolSettings) => Promise<boolean>;
}

const same = (a: FpmPoolSettings, b: FpmPoolSettings) => JSON.stringify(a) === JSON.stringify(b);

const KNOWN_PM: readonly FpmProcessManager[] = ['dynamic', 'static', 'ondemand'];
/** The backend reads `pm` straight from the user's php-fpm.conf, so a hand-edited file can hold
 *  anything; `php_save_pool`'s validator rejects an unknown value on save (shown inline via the
 *  page's ValidationOutput), but the select still needs an option for the value it is showing. */
const isKnownPm = (pm: string): pm is FpmProcessManager => (KNOWN_PM as readonly string[]).includes(pm);

const numberFields = [
  ['maxChildren', 'php.maxChildren'],
  ['startServers', 'php.startServers'],
  ['minSpareServers', 'php.minSpareServers'],
  ['maxSpareServers', 'php.maxSpareServers'],
  ['maxRequests', 'php.maxRequests'],
  ['requestTerminateTimeout', 'php.requestTerminateTimeout'],
] as const;

export function FpmPoolForm({ pool, saving, onSave }: FpmPoolFormProps) {
  const [draft, setDraft] = useState<FpmPoolSettings>(pool);
  // See PhpSettingsForm: resyncs the draft after a save the keyed remount didn't already handle.
  const poolRef = useRef(pool);
  poolRef.current = pool;
  const dirty = !same(draft, pool);
  useDirtyGuard('php-pool', dirty);
  const set = <K extends keyof FpmPoolSettings>(key: K, value: FpmPoolSettings[K]) =>
    setDraft((d) => ({ ...d, [key]: value }));
  const number = (value: string) => Math.max(0, Number.parseInt(value, 10) || 0);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    void onSave(draft).then((ok) => {
      if (ok) setDraft(poolRef.current);
    });
  };
  return (
    <Card title={t('php.poolTitle')} description={t('php.poolHint')}>
      <form className={styles.form} onSubmit={submit} aria-label={t('php.poolTitle')}>
        <Field label={t('php.pm')} htmlFor="php-pm">
          <select
            id="php-pm"
            className={styles.input}
            value={draft.pm}
            onChange={(e) => set('pm', e.target.value as FpmProcessManager)}
          >
            {!isKnownPm(draft.pm) ? <option value={draft.pm}>{draft.pm}</option> : null}
            <option value="dynamic">dynamic</option>
            <option value="static">static</option>
            <option value="ondemand">ondemand</option>
          </select>
        </Field>
        {numberFields.map(([key, labelKey]) => (
          <Field key={key} label={t(labelKey)} htmlFor={`php-${key}`}>
            <input
              id={`php-${key}`}
              type="number"
              min={0}
              className={styles.input}
              value={draft[key]}
              onChange={(e) => set(key, number(e.target.value))}
            />
          </Field>
        ))}
        <div className={styles.actions}>
          <Button type="submit" variant="primary" disabled={!dirty || saving} loading={saving}>
            {t('php.savePool')}
          </Button>
        </div>
      </form>
    </Card>
  );
}
