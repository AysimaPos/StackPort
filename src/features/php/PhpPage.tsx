import { useCallback, useEffect, useState } from 'react';
import { Button } from '../../components/Button/Button';
import { EmptyState } from '../../components/EmptyState/EmptyState';
import { PageHeader } from '../../components/PageHeader/PageHeader';
import { Tabs } from '../../components/Tabs/Tabs';
import { tabPanelProps } from '../../components/Tabs/tabPanel';
import { ValidationOutput } from '../../components/ValidationOutput/ValidationOutput';
import { mayLeavePage, unsavedQuestion } from '../../app/leaveGuard';
import { t } from '../../i18n';
import { toIpcError, type IpcError } from '../../lib/ipc';
import { askUser, type Question } from '../../stores/confirm';
import { useDirtyStore } from '../../stores/dirty';
import { usePhpConfigStore } from '../../stores/phpConfig';
import { notifyError, useToasts } from '../../stores/toasts';
import type { PhpSaveResult } from '../../types';
import { ExtensionList } from './ExtensionList';
import { FpmPoolForm } from './FpmPoolForm';
import { PhpIniEditor } from './PhpIniEditor';
import { PhpSettingsForm } from './PhpSettingsForm';
import styles from './PhpPage.module.css';

/** One id for the tablist and the panel it controls (WAI-ARIA tabs pattern). */
const PANEL_ID = 'php-series-panel';

/** Errors the validators produce belong next to the form; everything else is a toast. */
const isValidation = (e: IpcError) => e.kind === 'configInvalid' || e.kind === 'invalidInput';

/**
 * The two editors of the same `php.ini`, spelled the way `useDirtyGuard` keys them
 * (`PhpIniEditor` → `php-ini`, `PhpSettingsForm` → `php-settings`). A `string` here let a typo
 * through as "no sibling is dirty", which silently threw the other editor's draft away.
 */
type EditorKey = 'php-ini' | 'php-settings';

export function PhpPage() {
  const series = usePhpConfigStore((s) => s.series);
  const selected = usePhpConfigStore((s) => s.selected);
  const view = usePhpConfigStore((s) => s.view);
  const loading = usePhpConfigStore((s) => s.loading);
  const saving = usePhpConfigStore((s) => s.saving);
  const { loadSeries, select, saveSettings, savePool, saveIni, resetIni } = usePhpConfigStore.getState();
  const push = useToasts((s) => s.push);
  const [error, setError] = useState<IpcError | null>(null);
  // Distinguishes "haven't asked the backend yet" from "asked, and there is genuinely no
  // installed PHP" — without it, the empty state flashes for a frame before `loading` first
  // becomes true.
  const [loaded, setLoaded] = useState(false);
  // A failed first load used to fall through to "no PHP installed", which is a different (and
  // wrong) story; the page now shows what went wrong and offers to ask again.
  const [loadError, setLoadError] = useState<IpcError | null>(null);

  const reload = useCallback(() => {
    setLoadError(null);
    loadSeries()
      .catch((e) => setLoadError(toIpcError(e)))
      .finally(() => setLoaded(true));
  }, [loadSeries]);

  useEffect(() => {
    reload();
  }, [reload]);

  /**
   * A failure *after* the persist arrives as `reloadError`, carrying the kind it was raised with
   * — nothing is normalised at the seam. The single branch is on that kind: `configInvalid` means
   * the file the user just wrote was refused and is not in effect ("kaydedildi ama uygulanamadı");
   * any other kind means the render was fine and the reload itself failed, so the reload wording
   * stays and the error's own message goes under it rather than being hidden behind a
   * config-shaped sentence. `reloaded === false` with no error is simply "nothing was running".
   */
  const report = (result: PhpSaveResult) => {
    const vars = { series: result.view.series };
    if (result.reloaded) push({ tone: 'ok', title: t('php.savedReloaded', vars) });
    else if (result.reloadError)
      push({
        tone: 'warn',
        title:
          result.reloadError.kind === 'configInvalid'
            ? t('php.savedNotApplied', vars)
            : t('php.savedReloadFailed', vars),
        body: result.reloadError.hint,
        details: [result.reloadError.message, result.reloadError.details].filter(Boolean).join('\n'),
      });
    else push({ tone: 'info', title: t('php.savedNotRunning', vars) });
  };

  /**
   * The single funnel every save/reset goes through. `sibling` names the *other* editor of the
   * same file (the settings form and the raw editor are both keyed on `view.ini`, so a save from
   * one remounts the other and throws its draft away); the pool form edits php-fpm.conf and has
   * no sibling. `ask` is the action's own question (the reset has one). Both questions belong to
   * the same click, so they are asked as one dialog — never two stacked prompts. Declining leaves
   * everything exactly as it was.
   */
  const run = async (
    action: () => Promise<PhpSaveResult>,
    sibling?: EditorKey,
    ask?: Question,
  ): Promise<boolean> => {
    const unsaved = sibling && useDirtyStore.getState().flags[sibling] ? unsavedQuestion() : null;
    const question =
      ask && unsaved ? { ...ask, body: `${ask.body}\n${unsaved.title}. ${unsaved.body}` } : (ask ?? unsaved);
    if (question && !(await askUser(question))) return false;
    try {
      report(await action());
      setError(null);
      return true;
    } catch (e) {
      const err = toIpcError(e);
      if (isValidation(err)) setError(err);
      else notifyError(err);
      return false;
    }
  };

  const header = <PageHeader title={t('php.title')} description={t('php.description')} service="php" />;
  // Only the very first load replaces the page. A series switch keeps the header and the tab
  // strip mounted — unmounting them drops a keyboard user back to `body` (the roving-focus
  // effect in `Tabs` only moves focus while focus is already inside the tablist) and flashes
  // the page on every mouse switch; the loading hint goes below the tabs instead.
  if (!loaded)
    return (
      <div className={styles.page}>
        {header}
        <p className={styles.hint}>{t('common.loading')}</p>
      </div>
    );
  if (loadError)
    return (
      <div className={styles.page}>
        {header}
        <ValidationOutput
          title={t('common.loadFailed')}
          message={loadError.message}
          hint={loadError.hint}
          details={loadError.details}
        />
        <div className={styles.retry}>
          <Button onClick={reload}>{t('common.retry')}</Button>
        </div>
      </div>
    );
  if (series.length === 0)
    return (
      <div className={styles.page}>
        {header}
        <EmptyState title={t('php.noSeries')} />
      </div>
    );
  return (
    <div className={styles.page}>
      {header}
      <Tabs
        label={t('php.seriesTabs')}
        panelId={PANEL_ID}
        items={series.map((s) => ({ id: s, label: `PHP ${s}` }))}
        selected={selected}
        onSelect={async (s) => {
          // Re-picking the series we are already on changes nothing: no prompt, no reload.
          if (s === selected) return;
          if (!(await mayLeavePage())) return;
          setError(null);
          void select(s).catch(notifyError);
        }}
      />
      <div {...tabPanelProps(PANEL_ID, selected)} className={styles.content} aria-busy={loading}>
        {loading ? <p className={styles.hint}>{t('common.loading')}</p> : null}
        {!loading && view ? (
          <>
            {error ? (
              <ValidationOutput
                title={t('php.validationFailed')}
                message={error.message}
                hint={error.hint}
                details={error.details}
              />
            ) : null}
            <div className={styles.grid}>
              <PhpSettingsForm
                key={`settings-${view.series}-${view.ini}`}
                settings={view.settings}
                saving={saving}
                onSave={(s) => run(() => saveSettings(s), 'php-ini')}
              />
              <FpmPoolForm
                key={`pool-${view.series}-${view.fpm}`}
                pool={view.pool}
                saving={saving}
                onSave={(p) => run(() => savePool(p))}
              />
              <PhpIniEditor
                key={`ini-${view.series}-${view.ini}`}
                ini={view.ini}
                iniPath={view.iniPath}
                saving={saving}
                onSave={(text) => run(() => saveIni(text), 'php-settings')}
                onReset={() =>
                  run(() => resetIni(), 'php-settings', {
                    title: t('php.resetConfirm'),
                    body: t('php.resetConfirmBody'),
                    action: t('php.resetIni'),
                    danger: true,
                  })
                }
              />
              <ExtensionList extensions={view.extensions} version={view.version} />
            </div>
          </>
        ) : null}
      </div>
    </div>
  );
}
