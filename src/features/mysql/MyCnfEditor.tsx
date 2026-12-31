import { useRef, useState } from 'react';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { CodeEditor } from '../../components/Editor/CodeEditor';
import { t } from '../../i18n';
import { useDirtyGuard } from '../../stores/dirty';
import styles from './MysqlPage.module.css';

interface MyCnfEditorProps {
  cnf: string;
  cnfPath: string;
  saving: boolean;
  onSave: (text: string) => Promise<boolean>;
}

export function MyCnfEditor({ cnf, cnfPath, saving, onSave }: MyCnfEditorProps) {
  const [draft, setDraft] = useState(cnf);
  // See NginxSettingsForm: resyncs the draft after a save the keyed remount didn't already handle.
  const cnfRef = useRef(cnf);
  cnfRef.current = cnf;
  const dirty = draft !== cnf;
  useDirtyGuard('mysql-cnf', dirty);
  return (
    <Card
      title={t('mysql.cnfTitle')}
      actions={<span className={styles.path}>{cnfPath}</span>}
      description={t('mysql.cnfHint')}
    >
      <CodeEditor value={draft} onChange={setDraft} language="ini" label="my.cnf" />
      <div className={styles.actions}>
        <Button
          variant="primary"
          disabled={!dirty || saving}
          loading={saving}
          onClick={() => {
            void onSave(draft).then((ok) => {
              if (ok) setDraft(cnfRef.current);
            });
          }}
        >
          {t('mysql.saveCnf')}
        </Button>
      </div>
    </Card>
  );
}
