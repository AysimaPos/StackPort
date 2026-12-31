import { useRef, useState } from 'react';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { CodeEditor } from '../../components/Editor/CodeEditor';
import { t } from '../../i18n';
import { useDirtyGuard } from '../../stores/dirty';
import styles from './NginxPage.module.css';

interface CustomHttpEditorProps {
  text: string;
  path: string;
  saving: boolean;
  onSave: (text: string) => Promise<boolean>;
}

export function CustomHttpEditor({ text, path, saving, onSave }: CustomHttpEditorProps) {
  const [draft, setDraft] = useState(text);
  // See PhpSettingsForm: resyncs the draft after a save the keyed remount didn't already handle.
  const textRef = useRef(text);
  textRef.current = text;
  const dirty = draft !== text;
  useDirtyGuard('nginx-custom', dirty);
  return (
    <Card
      title={t('nginx.customTitle')}
      actions={<span className={styles.path}>{path}</span>}
      description={t('nginx.customHint')}
    >
      <CodeEditor value={draft} onChange={setDraft} language="nginx" label="custom/http.conf" />
      <div className={styles.actions}>
        <Button
          variant="primary"
          disabled={!dirty || saving}
          loading={saving}
          onClick={() => {
            void onSave(draft).then((ok) => {
              if (ok) setDraft(textRef.current);
            });
          }}
        >
          {t('nginx.saveCustom')}
        </Button>
      </div>
    </Card>
  );
}
