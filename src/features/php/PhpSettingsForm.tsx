import { useRef, useState, type FormEvent } from 'react';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { Field } from '../../components/Field/Field';
import { t } from '../../i18n';
import { useDirtyGuard } from '../../stores/dirty';
import type { PhpIniSettings } from '../../types';
import styles from './PhpPage.module.css';

interface PhpSettingsFormProps {
  settings: PhpIniSettings;
  saving: boolean;
  onSave: (settings: PhpIniSettings) => Promise<boolean>;
}

const same = (a: PhpIniSettings, b: PhpIniSettings) => JSON.stringify(a) === JSON.stringify(b);

export function PhpSettingsForm({ settings, saving, onSave }: PhpSettingsFormProps) {
  const [draft, setDraft] = useState<PhpIniSettings>(settings);
  // Tracks the latest `settings` prop so a successful save can resync the draft to it even when
  // the backend normalised the write back to the same file the keyed remount would have produced
  // anyway (no remount in that case, so `dirty` would otherwise stay stuck true).
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const dirty = !same(draft, settings);
  useDirtyGuard('php-settings', dirty);
  const set = <K extends keyof PhpIniSettings>(key: K, value: PhpIniSettings[K]) =>
    setDraft((d) => ({ ...d, [key]: value }));
  const number = (value: string) => Math.max(0, Number.parseInt(value, 10) || 0);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    void onSave(draft).then((ok) => {
      if (ok) setDraft(settingsRef.current);
    });
  };
  const text = (key: 'memoryLimit' | 'uploadMaxFilesize' | 'postMaxSize' | 'errorReporting' | 'timezone', label: string) => (
    <Field label={label} htmlFor={`php-${key}`}>
      <input id={`php-${key}`} className={styles.input} value={draft[key]} onChange={(e) => set(key, e.target.value)} />
    </Field>
  );
  const check = (key: 'displayErrors' | 'opcacheEnable' | 'opcacheValidateTimestamps', label: string) => (
    <label className={styles.check}>
      <input type="checkbox" checked={draft[key]} onChange={(e) => set(key, e.target.checked)} />
      {label}
    </label>
  );
  return (
    <Card title={t('php.settingsTitle')} description={t('php.settingsHint')}>
      <form className={styles.form} onSubmit={submit} aria-label={t('php.settingsTitle')}>
        {text('memoryLimit', t('php.memoryLimit'))}
        {text('uploadMaxFilesize', t('php.uploadMaxFilesize'))}
        {text('postMaxSize', t('php.postMaxSize'))}
        <Field label={t('php.maxExecutionTime')} htmlFor="php-maxExecutionTime">
          <input id="php-maxExecutionTime" type="number" min={0} className={styles.input} value={draft.maxExecutionTime} onChange={(e) => set('maxExecutionTime', number(e.target.value))} />
        </Field>
        <Field label={t('php.maxInputVars')} htmlFor="php-maxInputVars">
          <input id="php-maxInputVars" type="number" min={0} className={styles.input} value={draft.maxInputVars} onChange={(e) => set('maxInputVars', number(e.target.value))} />
        </Field>
        {text('errorReporting', t('php.errorReporting'))}
        {text('timezone', t('php.timezone'))}
        <div className={styles.checks}>
          {check('displayErrors', t('php.displayErrors'))}
          {check('opcacheEnable', t('php.opcacheEnable'))}
          {check('opcacheValidateTimestamps', t('php.opcacheValidateTimestamps'))}
        </div>
        <div className={styles.actions}>
          <Button type="submit" variant="primary" disabled={!dirty || saving} loading={saving}>
            {t('php.saveSettings')}
          </Button>
        </div>
      </form>
    </Card>
  );
}
