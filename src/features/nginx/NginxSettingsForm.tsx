import { useRef, useState, type FormEvent } from 'react';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { Field } from '../../components/Field/Field';
import { t } from '../../i18n';
import { useDirtyGuard } from '../../stores/dirty';
import type { NginxSettings } from '../../types';
import styles from './NginxPage.module.css';

interface NginxSettingsFormProps {
  settings: NginxSettings;
  saving: boolean;
  onSave: (settings: NginxSettings) => Promise<boolean>;
}

const same = (a: NginxSettings, b: NginxSettings) => JSON.stringify(a) === JSON.stringify(b);

export function NginxSettingsForm({ settings, saving, onSave }: NginxSettingsFormProps) {
  const [draft, setDraft] = useState<NginxSettings>(settings);
  // See PhpSettingsForm: resyncs the draft after a save the keyed remount didn't already handle.
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const dirty = !same(draft, settings);
  useDirtyGuard('nginx-settings', dirty);
  const set = <K extends keyof NginxSettings>(key: K, value: NginxSettings[K]) =>
    setDraft((d) => ({ ...d, [key]: value }));
  const number = (value: string) => Math.max(0, Number.parseInt(value, 10) || 0);
  /** Keeps the field inside the range `NginxSettings::validate` enforces, so a slip of the
   *  keyboard cannot reach the backend at all. An emptied field stays 0 (nothing typed yet). */
  const workers = (value: string) => {
    const n = number(value);
    return n === 0 ? 0 : Math.min(16, Math.max(1, n));
  };
  const submit = (e: FormEvent) => {
    e.preventDefault();
    void onSave(draft).then((ok) => {
      if (ok) setDraft(settingsRef.current);
    });
  };
  return (
    <Card title={t('nginx.settingsTitle')} description={t('nginx.settingsHint')}>
      <form className={styles.form} onSubmit={submit} aria-label={t('nginx.settingsTitle')}>
        <Field label={t('nginx.workerProcesses')} htmlFor="nginx-workerProcesses">
          <input
            id="nginx-workerProcesses"
            type="number"
            min={1}
            max={16}
            className={styles.input}
            value={draft.workerProcesses}
            onChange={(e) => set('workerProcesses', workers(e.target.value))}
          />
        </Field>
        <Field label={t('nginx.clientMaxBodySize')} htmlFor="nginx-clientMaxBodySize">
          <input
            id="nginx-clientMaxBodySize"
            className={styles.input}
            value={draft.clientMaxBodySize}
            onChange={(e) => set('clientMaxBodySize', e.target.value)}
          />
        </Field>
        <Field
          label={t('nginx.phpMyAdminBodySize')}
          htmlFor="nginx-phpMyAdminClientMaxBodySize"
          hint={t('nginx.phpMyAdminBodySizeHint')}
        >
          <input
            id="nginx-phpMyAdminClientMaxBodySize"
            className={styles.input}
            value={draft.phpMyAdminClientMaxBodySize}
            onChange={(e) => set('phpMyAdminClientMaxBodySize', e.target.value)}
          />
        </Field>
        <Field label={t('nginx.keepaliveTimeout')} htmlFor="nginx-keepaliveTimeout">
          <input
            id="nginx-keepaliveTimeout"
            type="number"
            min={0}
            max={3600}
            className={styles.input}
            value={draft.keepaliveTimeout}
            onChange={(e) => set('keepaliveTimeout', number(e.target.value))}
          />
        </Field>
        <div className={styles.checks}>
          <label className={styles.check}>
            <input type="checkbox" checked={draft.gzip} onChange={(e) => set('gzip', e.target.checked)} />
            {t('nginx.gzip')}
          </label>
        </div>
        <div className={styles.actions}>
          <Button type="submit" variant="primary" disabled={!dirty || saving} loading={saving}>
            {t('nginx.saveSettings')}
          </Button>
        </div>
      </form>
    </Card>
  );
}
