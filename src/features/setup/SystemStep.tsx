import { useEffect, useState } from 'react';
import { Badge } from '../../components/Badge/Badge';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { ValidationOutput } from '../../components/ValidationOutput/ValidationOutput';
import { t } from '../../i18n';
import { ipc, toIpcError, type IpcError } from '../../lib/ipc';
import { PathCard } from '../settings/PathCard';
import { useDnsStore } from '../../stores/dns';
import { useSettingsStore } from '../../stores/settings';
import { useSetupStore } from '../../stores/setup';
import { useSslStore } from '../../stores/ssl';
import { notifyError } from '../../stores/toasts';
import styles from './SetupWizard.module.css';

function DnsResolverCard() {
  const view = useDnsStore((s) => s.view);
  const saving = useDnsStore((s) => s.saving);
  const load = useDnsStore((s) => s.load);
  const installResolvers = useDnsStore((s) => s.installResolvers);
  const [error, setError] = useState<IpcError | null>(null);

  useEffect(() => {
    load().catch(notifyError);
  }, [load]);

  const install = async () => {
    setError(null);
    try {
      await installResolvers();
    } catch (e) {
      setError(toIpcError(e));
    }
  };

  const done =
    !!view && view.tlds.every((row) => row.resolver.state === 'ok' || row.resolver.state === 'builtin');

  return (
    <Card
      title={t('setup.dnsTitle')}
      description={view ? t('setup.dnsBody', { dir: view.resolverDir }) : undefined}
    >
      {view ? (
        <>
          <pre className={styles.pre}>{view.resolverContent}</pre>
          <div className={styles.cardActions}>
            {done ? (
              <Badge tone="ok">{t('setup.dnsDone')}</Badge>
            ) : (
              <Button variant="tinted" onClick={() => void install()} disabled={saving} loading={saving}>
                {t('setup.dnsAction')}
              </Button>
            )}
          </div>
        </>
      ) : (
        <p className={styles.hint}>{t('common.loading')}</p>
      )}
      {error ? (
        <div className={styles.cardError}>
          <ValidationOutput title={error.message} hint={t('setup.dnsSkippedHint')} tone="info" />
        </div>
      ) : null}
    </Card>
  );
}

function SslTrustCard() {
  const view = useSslStore((s) => s.view);
  const saving = useSslStore((s) => s.saving);
  const load = useSslStore((s) => s.load);
  const trust = useSslStore((s) => s.trust);
  const applyFirefox = useSslStore((s) => s.applyFirefox);
  const [error, setError] = useState<IpcError | null>(null);

  useEffect(() => {
    load().catch(notifyError);
  }, [load]);

  const runTrust = async () => {
    setError(null);
    try {
      await trust();
    } catch (e) {
      const err = toIpcError(e);
      setError(err);
      // The CA may already have been created on disk before the keychain dialog was dismissed, so
      // a cancelled trust still needs a fresh status fetch to show it (as "not trusted yet").
      if (err.kind === 'cancelled') load().catch(notifyError);
    }
  };
  const runFirefox = async () => {
    setError(null);
    try {
      await applyFirefox();
    } catch (e) {
      setError(toIpcError(e));
    }
  };

  const showFirefox = !!view && view.firefox.installed && !view.firefox.caInstalled;

  return (
    <Card title={t('setup.sslTitle')} description={t('setup.sslBody')}>
      {view ? (
        <>
          <div className={styles.cardActions}>
            {view.trusted ? (
              <Badge tone="ok">{t('setup.sslDone')}</Badge>
            ) : (
              <Button variant="tinted" onClick={() => void runTrust()} disabled={saving} loading={saving}>
                {t('setup.sslAction')}
              </Button>
            )}
          </div>
          {showFirefox ? (
            <>
              <p className={styles.hint}>{t('ssl.firefoxHint')}</p>
              <div className={styles.cardActions}>
                <Button onClick={() => void runFirefox()} disabled={saving} loading={saving}>
                  {t('setup.firefoxAction')}
                </Button>
              </div>
            </>
          ) : null}
        </>
      ) : (
        <p className={styles.hint}>{t('common.loading')}</p>
      )}
      {error ? (
        <div className={styles.cardError}>
          <ValidationOutput title={error.message} hint={error.hint} tone="info" />
        </div>
      ) : null}
    </Card>
  );
}

/**
 * The terminal integration, in the wizard. It is the Settings page's own card — one definition of
 * the wording, the per-file states and the "one broken file is a reason to stop" rule — wrapped
 * in the view it needs, which nothing has loaded yet at this point in the wizard.
 */
function PathIntegrationCard() {
  const view = useSettingsStore((s) => s.view);
  const saving = useSettingsStore((s) => s.saving);
  const { loadView, setPathIntegration } = useSettingsStore.getState();
  const [error, setError] = useState<IpcError | null>(null);

  useEffect(() => {
    loadView().catch((e) => setError(toIpcError(e)));
  }, [loadView]);

  if (view) return <PathCard view={view} saving={saving} onToggle={setPathIntegration} />;
  return (
    <Card title={t('settings.path')}>
      {error ? (
        <ValidationOutput title={t('common.loadFailed')} message={error.message} hint={error.hint} />
      ) : (
        <p className={styles.hint}>{t('common.loading')}</p>
      )}
    </Card>
  );
}

const OPTIONAL_STEPS = ['dns', 'ssl', 'path'] as const;

export function SystemStep({ onNext, onBack }: { onNext: () => void; onBack?: () => void }) {
  const info = useSetupStore((s) => s.info);

  // "Devam" always advances: any step still pending is recorded as skipped in the background,
  // but a rejection here (e.g. the backend is unreachable) never blocks moving on — this step is
  // optional by design, mirroring the cards' own skippable actions above.
  const continueClick = () => {
    for (const step of OPTIONAL_STEPS) {
      if ((info?.setup?.[step] ?? 'pending') === 'pending') ipc.setupSkipStep(step).catch(notifyError);
    }
    onNext();
  };

  return (
    <div>
      <h1 className={styles.title}>{t('setup.systemTitle')}</h1>
      <p className={styles.description}>{t('setup.systemIntro')}</p>
      <div className={styles.cards}>
        <DnsResolverCard />
        <SslTrustCard />
        <PathIntegrationCard />
      </div>
      <div className={styles.actions}>
        {onBack ? (
          <Button className={styles.back} variant="ghost" onClick={onBack}>
            {t('common.back')}
          </Button>
        ) : null}
        <Button variant="primary" onClick={continueClick}>
          {t('common.continue')}
        </Button>
      </div>
    </div>
  );
}
