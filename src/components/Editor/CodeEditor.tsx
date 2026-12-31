import { useRef } from 'react';
import { useCodeMirror, type EditorLanguage } from './useCodeMirror';
import styles from './CodeEditor.module.css';

interface CodeEditorProps {
  value: string;
  onChange?: (value: string) => void;
  language: EditorLanguage;
  readOnly?: boolean;
  /** Accessible name of the editor region (e.g. the file name). */
  label: string;
  id?: string;
}

const noop = () => undefined;

export function CodeEditor({ value, onChange, language, readOnly = false, label, id }: CodeEditorProps) {
  const host = useRef<HTMLDivElement | null>(null);
  useCodeMirror(host, { value, language, readOnly, onChange: onChange ?? noop });
  return (
    <div
      ref={host}
      id={id}
      className={styles.editor}
      role="region"
      aria-label={label}
      data-readonly={readOnly ? 'true' : undefined}
    />
  );
}
