import { useRef, useState, type FormEvent } from 'react';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { Field } from '../../components/Field/Field';
import { t } from '../../i18n';
import { useDirtyGuard } from '../../stores/dirty';
import type { MysqlSettings } from '../../types';
import styles from './MysqlPage.module.css';

interface MysqlSettingsFormProps {
  settings: MysqlSettings;
  saving: boolean;
  onSave: (settings: MysqlSettings) => Promise<boolean>;
}

const same = (a: MysqlSettings, b: MysqlSettings) => JSON.stringify(a) === JSON.stringify(b);

export function MysqlSettingsForm({ settings, saving, onSave }: MysqlSettingsFormProps) {
  const [draft, setDraft] = useState<MysqlSettings>(settings);
  // See NginxSettingsForm: resyncs the draft after a save the keyed remount didn't already handle.
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const dirty = !same(draft, settings);
  useDirtyGuard('mysql-settings', dirty);
  const set = <K extends keyof MysqlSettings>(key: K, value: MysqlSettings[K]) =>
    setDraft((d) => ({ ...d, [key]: value }));
  const number = (value: string) => Math.max(0, Number.parseInt(value, 10) || 0);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    void onSave(draft).then((ok) => {
      if (ok) setDraft(settingsRef.current);
    });
  };
  return (
    <Card title={t('mysql.settingsTitle')} description={t('mysql.settingsHint')}>
      <form className={styles.form} onSubmit={submit} aria-label={t('mysql.settingsTitle')}>
        <Field label={t('mysql.innodbBufferPoolSize')} htmlFor="mysql-innodbBufferPoolSize">
          <input
            id="mysql-innodbBufferPoolSize"
            className={styles.input}
            value={draft.innodbBufferPoolSize}
            onChange={(e) => set('innodbBufferPoolSize', e.target.value)}
          />
        </Field>
        <Field label={t('mysql.maxConnections')} htmlFor="mysql-maxConnections">
          <input
            id="mysql-maxConnections"
            type="number"
            min={10}
            max={1000}
            className={styles.input}
            value={draft.maxConnections}
            onChange={(e) => set('maxConnections', number(e.target.value))}
          />
        </Field>
        <Field label={t('mysql.innodbFlushLogAtTrxCommit')} htmlFor="mysql-innodbFlushLogAtTrxCommit">
          <select
            id="mysql-innodbFlushLogAtTrxCommit"
            className={styles.input}
            value={draft.innodbFlushLogAtTrxCommit}
            onChange={(e) => set('innodbFlushLogAtTrxCommit', Number(e.target.value) as 0 | 1 | 2)}
          >
            <option value={0}>0</option>
            <option value={1}>1</option>
            <option value={2}>2</option>
          </select>
        </Field>
        <div className={styles.checks}>
          <label className={styles.check}>
            <input
              type="checkbox"
              checked={draft.performanceSchema}
              onChange={(e) => set('performanceSchema', e.target.checked)}
            />
            {t('mysql.performanceSchema')}
          </label>
        </div>
        <div className={styles.actions}>
          <Button type="submit" variant="primary" disabled={!dirty || saving} loading={saving}>
            {t('mysql.saveSettings')}
          </Button>
        </div>
      </form>
    </Card>
  );
}
