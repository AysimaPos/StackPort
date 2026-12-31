import { useState } from 'react';
import { Card } from '../../components/Card/Card';
import { CodeEditor } from '../../components/Editor/CodeEditor';
import { t } from '../../i18n';
import type { GeneratedFile } from '../../types';
import styles from './NginxPage.module.css';

export function GeneratedPreview({ files }: { files: GeneratedFile[] }) {
  const [name, setName] = useState(files[0]?.name ?? '');
  const file = files.find((f) => f.name === name) ?? files[0];
  if (!file) return null;
  return (
    <Card
      title={t('nginx.generatedTitle')}
      description={t('nginx.generatedHint')}
      actions={
        <select
          className={styles.select}
          aria-label={t('nginx.generatedTitle')}
          value={file.name}
          onChange={(e) => setName(e.target.value)}
        >
          {files.map((f) => (
            <option key={f.name} value={f.name}>
              {f.name}
            </option>
          ))}
        </select>
      }
    >
      <CodeEditor key={file.name} value={file.content} language="nginx" readOnly label={file.name} />
    </Card>
  );
}
