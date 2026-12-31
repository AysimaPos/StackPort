import { useRef, useState, type FormEvent } from 'react';
import { Link } from 'react-router';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { Field } from '../../components/Field/Field';
import { t, type MessageKey } from '../../i18n';
import type { ConfigPatch, Language, SettingsView, Theme, WindowMode } from '../../types';
import styles from './SettingsPage.module.css';

interface GeneralCardProps {
  view: SettingsView;
  saving: boolean;
  /** Something dangerous is running elsewhere on the page (an uninstall): the save is out of
   *  reach, but nothing here is in flight — so the button goes disabled, never busy. */
  locked?: boolean;
  /** Never rejects: the page owns the toast, the applied list and the pending panel. */
  onSave: (patch: ConfigPatch) => Promise<void>;
}

interface Draft {
  theme: Theme;
  language: Language;
  windowMode: WindowMode;
  startHidden: boolean;
  defaultPhp: string | null;
  restartEnabled: boolean;
  maxRestarts: number;
  windowSeconds: number;
}

const THEMES: Array<[Theme, MessageKey]> = [
  ['system', 'settings.themeSystem'],
  ['light', 'settings.themeLight'],
  ['dark', 'settings.themeDark'],
];
const LANGUAGES: Array<[Language, MessageKey]> = [
  ['tr', 'settings.languageTr'],
  ['en', 'settings.languageEn'],
];
const WINDOW_MODES: Array<[WindowMode, MessageKey]> = [
  ['maximized', 'settings.windowMaximized'],
  ['fullscreen', 'settings.windowFullscreen'],
  ['normal', 'settings.windowNormal'],
];

const draftOf = (view: SettingsView): Draft => ({
  theme: view.config.theme,
  language: view.config.language,
  windowMode: view.config.windowMode,
  startHidden: view.config.startHidden,
  defaultPhp: view.config.defaultPhp,
  restartEnabled: view.config.restartPolicy.enabled,
  maxRestarts: view.config.restartPolicy.maxRestarts,
  windowSeconds: view.config.restartPolicy.windowSeconds,
});

const number = (value: string, max: number) => Math.min(max, Math.max(0, Number.parseInt(value, 10) || 0));

export function GeneralCard({ view, saving, locked = false, onSave }: GeneralCardProps) {
  const saved = draftOf(view);
  const [draft, setDraft] = useState<Draft>(saved);
  // Adjusting state while rendering (React's documented alternative to a sync effect): when the
  // backend hands back a different configuration — after this form's own save, or after one made
  // elsewhere — the draft follows it, unless the user has edits of their own in it.
  const seen = useRef(saved);
  if (JSON.stringify(seen.current) !== JSON.stringify(saved)) {
    const untouched = JSON.stringify(draft) === JSON.stringify(seen.current);
    seen.current = saved;
    if (untouched) setDraft(saved);
  }
  const dirty = JSON.stringify(draft) !== JSON.stringify(saved);
  const set = <K extends keyof Draft>(key: K, value: Draft[K]) => setDraft((d) => ({ ...d, [key]: value }));

  const submit = (e: FormEvent) => {
    e.preventDefault();
    void onSave({
      theme: draft.theme,
      language: draft.language,
      windowMode: draft.windowMode,
      startHidden: draft.startHidden,
      defaultPhp: draft.defaultPhp,
      restartPolicy: {
        enabled: draft.restartEnabled,
        maxRestarts: draft.maxRestarts,
        windowSeconds: draft.windowSeconds,
      },
    });
  };

  return (
    <Card title={t('settings.general')}>
      <form className={styles.form} onSubmit={submit} aria-label={t('settings.general')}>
        <Field label={t('settings.theme')} htmlFor="settings-theme">
          <select
            id="settings-theme"
            className={styles.input}
            value={draft.theme}
            onChange={(e) => set('theme', e.target.value as Theme)}
          >
            {THEMES.map(([value, label]) => (
              <option key={value} value={value}>
                {t(label)}
              </option>
            ))}
          </select>
        </Field>
        <Field
          label={t('settings.language')}
          hint={t('settings.languageHint')}
          htmlFor="settings-language"
        >
          <select
            id="settings-language"
            className={styles.input}
            value={draft.language}
            onChange={(e) => set('language', e.target.value as Language)}
          >
            {LANGUAGES.map(([value, label]) => (
              <option key={value} value={value}>
                {t(label)}
              </option>
            ))}
          </select>
        </Field>
        <Field label={t('settings.windowMode')} htmlFor="settings-window-mode">
          <select
            id="settings-window-mode"
            className={styles.input}
            value={draft.windowMode}
            onChange={(e) => set('windowMode', e.target.value as WindowMode)}
          >
            {WINDOW_MODES.map(([value, label]) => (
              <option key={value} value={value}>
                {t(label)}
              </option>
            ))}
          </select>
        </Field>
        <Field
          label={t('settings.defaultPhp')}
          hint={t('settings.defaultPhpHint')}
          htmlFor="settings-default-php"
        >
          <select
            id="settings-default-php"
            className={styles.input}
            value={draft.defaultPhp ?? ''}
            onChange={(e) => set('defaultPhp', e.target.value === '' ? null : e.target.value)}
          >
            <option value="">{t('common.default')}</option>
            {view.phpSeries.map((series) => (
              <option key={series} value={series}>
                {series}
              </option>
            ))}
          </select>
        </Field>
        <Field label={t('settings.restartMax')} htmlFor="settings-max-restarts">
          <input
            id="settings-max-restarts"
            className={styles.input}
            type="number"
            min={0}
            max={99}
            value={draft.maxRestarts}
            onChange={(e) => set('maxRestarts', number(e.target.value, 99))}
          />
        </Field>
        <Field label={t('settings.restartWindow')} htmlFor="settings-restart-window">
          <input
            id="settings-restart-window"
            className={styles.input}
            type="number"
            min={0}
            max={3600}
            value={draft.windowSeconds}
            onChange={(e) => set('windowSeconds', number(e.target.value, 3600))}
          />
        </Field>
        <div className={styles.checks}>
          <label className={styles.check}>
            <input
              type="checkbox"
              checked={draft.startHidden}
              onChange={(e) => set('startHidden', e.target.checked)}
            />
            {t('settings.startHidden')}
          </label>
          <p className={styles.hint}>{t('settings.startHiddenHint')}</p>
          <label className={styles.check}>
            <input
              type="checkbox"
              checked={draft.restartEnabled}
              onChange={(e) => set('restartEnabled', e.target.checked)}
            />
            {t('settings.restartPolicy')}
          </label>
        </div>
        <div className={styles.actions}>
          <Button type="submit" variant="primary" disabled={!dirty || saving || locked} loading={saving}>
            {t('settings.save')}
          </Button>
        </div>
      </form>
      <div className={styles.section}>
        {/* Read-only here by design (spec §3.3), so the page that does own them is one click
            away rather than only named in the sentence below. */}
        <div className={styles.sectionHead}>
          <h3 className={styles.subTitle}>{t('settings.tlds')}</h3>
          <Link to="/dns">
            <Button size="sm">{t('settings.tldsOpenDns')}</Button>
          </Link>
        </div>
        <p className={styles.hint}>{t('settings.tldsHint')}</p>
        <ul className={styles.tlds}>
          {view.config.tlds.map((tld) => (
            <li key={tld} className={styles.detail}>
              .{tld}
            </li>
          ))}
        </ul>
      </div>
    </Card>
  );
}
