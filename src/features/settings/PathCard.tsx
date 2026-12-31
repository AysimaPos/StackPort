import { useState } from 'react';
import { Badge, type BadgeTone } from '../../components/Badge/Badge';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { ValidationOutput } from '../../components/ValidationOutput/ValidationOutput';
import { t, type MessageKey } from '../../i18n';
import { toIpcError, type IpcError } from '../../lib/ipc';
import { reportError } from '../../stores/toasts';
import type { BlockState, SettingsView } from '../../types';
import styles from './SettingsPage.module.css';

interface PathCardProps {
  view: SettingsView;
  saving: boolean;
  /** Something dangerous is running elsewhere on the page (an uninstall): the toggle is out of
   *  reach, but nothing here is in flight — so the button goes disabled, never busy. */
  locked?: boolean;
  /** May reject (a startup file we cannot write): this card shows the backend's message. */
  onToggle: (enabled: boolean) => Promise<void>;
}

const STATE: Record<BlockState['state'], { tone: BadgeTone; label: MessageKey }> = {
  ok: { tone: 'ok', label: 'settings.pathStateOk' },
  missing: { tone: 'neutral', label: 'settings.pathStateMissing' },
  stale: { tone: 'warn', label: 'settings.pathStateStale' },
  broken: { tone: 'danger', label: 'settings.pathStateBroken' },
  brokenLink: { tone: 'danger', label: 'settings.pathStateBrokenLink' },
};

/**
 * The `# StackPort` block in the shell startup files. "Added" is not a single flag: each file
 * carries its own state, and one broken file is a reason to stop rather than to overwrite it.
 */
export function PathCard({ view, saving, locked = false, onToggle }: PathCardProps) {
  const [error, setError] = useState<IpcError | null>(null);
  const files = view.pathIntegration;
  const enabled = files.some((file) => file.state.state === 'ok');
  const broken = files.some((file) => file.state.state === 'broken');
  // A dangling symlink is not something a retry can fix in one direction only: `enable` reaches
  // `write_target`, which refuses to replace a broken link with a regular file, and the whole call
  // fails. `disable` does not — `read_or_empty` sees no file, `remove_block('')` changes nothing,
  // the dangling file is skipped and the healthy one is rewritten — so taking StackPort out of
  // PATH stays available. Only the impossible direction is left unoffered.
  const brokenLink = files.some((file) => file.state.state === 'brokenLink');
  const hideToggle = brokenLink && !enabled;

  const toggle = async () => {
    setError(null);
    try {
      await onToggle(!enabled);
    } catch (e) {
      setError(toIpcError(e));
      reportError(e);
    }
  };

  return (
    <Card title={t('settings.path')} description={t('settings.pathHint')}>
      <ul className={styles.rows}>
        {files.map((file) => {
          const state = STATE[file.state.state];
          return (
            <li key={file.path} className={styles.row}>
              <span className={styles.detail}>{file.path}</span>
              <Badge tone={state.tone}>{t(state.label)}</Badge>
              {file.state.state === 'stale' ? <span className={styles.detail}>{file.state.root}</span> : null}
            </li>
          );
        })}
      </ul>
      {broken ? <p className={styles.note}>{t('settings.pathBrokenHint')}</p> : null}
      {brokenLink ? <p className={styles.note}>{t('settings.pathBrokenLinkHint')}</p> : null}
      {error ? (
        <ValidationOutput
          title={t('settings.pathWriteFailed')}
          message={error.message}
          hint={error.hint}
          details={error.details}
        />
      ) : null}
      {hideToggle ? null : (
        <div className={styles.actions}>
          <Button
            variant={enabled ? 'secondary' : 'primary'}
            disabled={broken || saving || locked}
            loading={saving}
            onClick={() => void toggle()}
          >
            {enabled ? t('settings.pathDisable') : t('settings.pathEnable')}
          </Button>
        </div>
      )}
      <p className={styles.hint}>{t('settings.pathNote')}</p>
    </Card>
  );
}
