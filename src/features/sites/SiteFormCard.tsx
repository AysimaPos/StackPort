import { useState, type FormEvent } from 'react';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { Field } from '../../components/Field/Field';
import { t } from '../../i18n';
import { useSitesStore } from '../../stores/sites';
import { reportError } from '../../stores/toasts';
import type { Detection, SiteForm, SiteKind, SitesView, SiteView } from '../../types';
import {
  checkDraft,
  constraintMinSeries,
  DETECTED_MESSAGE,
  draftOf,
  KINDS,
  olderThan,
  toForm,
  type Draft,
} from './siteForm';
import styles from './SitesPage.module.css';

interface SiteFormCardProps {
  view: SitesView;
  /** `null` adds a new site; a site edits that one. */
  initial: SiteView | null;
  saving: boolean;
  /** The list this form was opened over cannot be read, so saving it would be doomed. Save is
   *  out of reach; Cancel and every field stay live, because losing the typing would be worse. */
  blocked?: boolean;
  onSubmit: (form: SiteForm) => Promise<void>;
  onCancel: () => void;
}

export function SiteFormCard({
  view,
  initial,
  saving,
  blocked = false,
  onSubmit,
  onCancel,
}: SiteFormCardProps) {
  const [draft, setDraft] = useState<Draft>(() => draftOf(initial, view));
  const [detected, setDetected] = useState<Detection | null>(null);
  // `detect` and `pick_folder` are reads, so the store's `saving` flag never covers them.
  const [detecting, setDetecting] = useState(false);
  const set = <K extends keyof Draft>(key: K, value: Draft[K]) => setDraft((d) => ({ ...d, [key]: value }));

  const check = checkDraft(draft, view, initial);

  // An untouched field is not an error yet — the message appears once there is something to judge.
  const domainError =
    draft.domain.trim().length === 0
      ? undefined
      : check.domainInvalid
        ? t('sites.domainInvalid')
        : check.domainTaken
          ? t('sites.domainTaken')
          : undefined;

  const floor = detected?.phpConstraint ? constraintMinSeries(detected.phpConstraint) : null;
  const constraintHint =
    floor !== null && draft.kind !== 'static' && draft.php !== null && olderThan(draft.php, floor)
      ? t('sites.phpConstraint', { series: floor })
      : null;

  const choose = async () => {
    setDetecting(true);
    try {
      const path = await useSitesStore.getState().pickFolder();
      if (path === null) return;
      const found = await useSitesStore.getState().detect(path);
      setDetected(found);
      // The name and the domain are only proposed while they are still blank: re-pointing an
      // existing site at a moved folder must not silently rename it or move its certificate.
      setDraft((d) => ({
        ...d,
        path: found.path,
        publicPath: found.publicPath,
        kind: found.kind,
        php: found.kind === 'static' ? d.php : (found.suggestedPhp ?? d.php),
        name: d.name.trim().length === 0 ? found.suggestedName : d.name,
        domain: d.domain.trim().length === 0 ? found.suggestedDomain : d.domain,
      }));
    } catch (e) {
      reportError(e);
    } finally {
      setDetecting(false);
    }
  };

  const submit = (e: FormEvent) => {
    e.preventDefault();
    if (!check.valid || saving) return;
    void onSubmit(toForm(draft, check));
  };

  const title = t(initial ? 'sites.formEditTitle' : 'sites.formAddTitle');
  return (
    <Card title={title}>
      <form className={styles.form} onSubmit={submit} aria-label={title}>
        <Field label={t('sites.folder')} htmlFor="site-path" hint={t('sites.folderHint')} layout="wide">
          <div className={styles.folderRow}>
            <input
              id="site-path"
              className={styles.input}
              value={draft.path}
              placeholder={view.wwwDir}
              readOnly
            />
            <Button onClick={() => void choose()} loading={detecting}>
              {t('sites.chooseFolder')}
            </Button>
          </div>
        </Field>
        {detected ? <p className={styles.detected}>{t(DETECTED_MESSAGE[detected.kind])}</p> : null}
        {constraintHint ? <p className={styles.detected}>{constraintHint}</p> : null}
        {view.tlds.length === 0 ? <p className={styles.note}>{t('sites.noTld')}</p> : null}
        {view.phpSeries.length === 0 ? <p className={styles.note}>{t('sites.noPhp')}</p> : null}
        <Field label={t('sites.name')} htmlFor="site-name" layout="wide">
          <input
            id="site-name"
            className={styles.input}
            value={draft.name}
            onChange={(e) => set('name', e.target.value)}
          />
        </Field>
        <Field
          label={t('sites.domain')}
          htmlFor="site-domain"
          layout="wide"
          hint={t('sites.domainHint', { tlds: check.suffixes.map((s) => `.${s}`).join(', ') })}
          error={domainError}
        >
          <input
            id="site-domain"
            className={styles.input}
            value={draft.domain}
            onChange={(e) => set('domain', e.target.value)}
          />
        </Field>
        <Field label={t('sites.aliases')} htmlFor="site-aliases" layout="wide" hint={t('sites.aliasesHint')}>
          <input
            id="site-aliases"
            className={styles.input}
            value={draft.aliases}
            onChange={(e) => set('aliases', e.target.value)}
          />
        </Field>
        <Field label={t('sites.detectedKind')} htmlFor="site-kind" layout="wide">
          <select
            id="site-kind"
            className={styles.select}
            value={draft.kind}
            onChange={(e) => set('kind', e.target.value as SiteKind)}
          >
            {KINDS.map((k) => (
              <option key={k} value={k}>
                {t(`sites.kind.${k}`)}
              </option>
            ))}
          </select>
        </Field>
        {draft.kind !== 'static' && view.phpSeries.length > 0 ? (
          <Field label={t('sites.php')} htmlFor="site-php" layout="wide">
            <select
              id="site-php"
              className={styles.select}
              value={draft.php ?? ''}
              onChange={(e) => set('php', e.target.value)}
            >
              {draft.php !== null && !view.phpSeries.includes(draft.php) ? (
                <option value={draft.php}>{draft.php}</option>
              ) : null}
              {view.phpSeries.map((series) => (
                <option key={series} value={series}>
                  {series}
                </option>
              ))}
            </select>
          </Field>
        ) : null}
        <Field
          label={t('sites.publicPath')}
          htmlFor="site-publicPath"
          layout="wide"
          hint={t('sites.publicPathHint')}
          error={check.publicPathInvalid ? t('sites.publicPathInvalid') : undefined}
        >
          <input
            id="site-publicPath"
            className={styles.input}
            value={draft.publicPath}
            onChange={(e) => set('publicPath', e.target.value)}
          />
        </Field>
        <Field
          label={t('sites.maxBodySize')}
          htmlFor="site-maxBodySize"
          layout="wide"
          hint={t('sites.maxBodySizeHint')}
          error={check.sizeInvalid ? t('sites.maxBodySizeInvalid') : undefined}
        >
          <input
            id="site-maxBodySize"
            className={styles.input}
            value={draft.maxBodySize}
            onChange={(e) => set('maxBodySize', e.target.value)}
          />
        </Field>
        <div className={styles.checks}>
          <label className={styles.check}>
            <input type="checkbox" checked={draft.ssl} onChange={(e) => set('ssl', e.target.checked)} />
            {t('sites.sslLabel')}
          </label>
          <label className={styles.check}>
            <input
              type="checkbox"
              checked={draft.ssl && draft.forceHttps}
              disabled={!draft.ssl}
              onChange={(e) => set('forceHttps', e.target.checked)}
            />
            {t('sites.forceHttpsLabel')}
          </label>
        </div>
        <div className={styles.formActions}>
          <Button variant="ghost" onClick={onCancel} disabled={saving}>
            {t('common.cancel')}
          </Button>
          <Button
            type="submit"
            variant="primary"
            disabled={!check.valid || saving || blocked}
            loading={saving}
          >
            {t('sites.save')}
          </Button>
        </div>
      </form>
    </Card>
  );
}
