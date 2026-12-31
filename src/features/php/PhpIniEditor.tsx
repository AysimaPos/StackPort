import { useRef, useState } from 'react';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { CodeEditor } from '../../components/Editor/CodeEditor';
import { t } from '../../i18n';
import { useDirtyGuard } from '../../stores/dirty';
import styles from './PhpPage.module.css';

interface PhpIniEditorProps {
  ini: string;
  iniPath: string;
  saving: boolean;
  onSave: (text: string) => Promise<boolean>;
  onReset: () => Promise<boolean>;
}

export function PhpIniEditor({ ini, iniPath, saving, onSave, onReset }: PhpIniEditorProps) {
  const [text, setText] = useState(ini);
  // See PhpSettingsForm: resyncs the draft after a save/reset the keyed remount didn't already
  // handle (e.g. the backend normalised the file back to bytes identical to what was there).
  const iniRef = useRef(ini);
  iniRef.current = ini;
  const dirty = text !== ini;
  useDirtyGuard('php-ini', dirty);
  return (
    <Card
      className={styles.wide}
      title={t('php.iniTitle')}
      actions={<span className={styles.path}>{iniPath}</span>}
      description={t('php.iniHint')}
    >
      <CodeEditor value={text} onChange={setText} language="ini" label="php.ini" />
      <div className={styles.actions}>
        <Button
          variant="ghost"
          disabled={saving}
          // The confirm lives in `PhpPage.run`: the reset question and the unsaved-sibling
          // warning belong to the same click and are asked as one dialog, not two.
          onClick={() => {
            void onReset().then((ok) => {
              if (ok) setText(iniRef.current);
            });
          }}
        >
          {t('php.resetIni')}
        </Button>
        <Button
          variant="primary"
          disabled={!dirty || saving}
          loading={saving}
          onClick={() => {
            void onSave(text).then((ok) => {
              if (ok) setText(iniRef.current);
            });
          }}
        >
          {t('php.saveIni')}
        </Button>
      </div>
    </Card>
  );
}
