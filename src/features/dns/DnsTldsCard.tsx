import { useState, type FormEvent } from 'react';
import { Badge, type BadgeTone } from '../../components/Badge/Badge';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { Field } from '../../components/Field/Field';
import { t } from '../../i18n';
import { askUser } from '../../stores/confirm';
import type { ResolverState, TldStatus } from '../../types';
import styles from './DnsPage.module.css';

interface DnsTldsCardProps {
  tlds: TldStatus[];
  resolverDir: string;
  resolverContent: string;
  saving: boolean;
  onInstallResolvers: () => Promise<boolean>;
  onAddTld: (tld: string) => Promise<boolean>;
  onRemoveTld: (tld: string) => Promise<boolean>;
}

/** Mirrors the backend's suffix validation (spec §4.8): lower-case letters, digits and hyphens,
 *  1-63 characters, never starting or ending with a hyphen. */
const TLD_RE = /^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$/;

const normalizeTld = (raw: string): string => raw.trim().replace(/^\.+/, '').toLowerCase();

const badgeTone: Record<ResolverState['state'], BadgeTone> = {
  ok: 'ok',
  missing: 'warn',
  foreign: 'danger',
  builtin: 'info',
  stale: 'warn',
};

export function DnsTldsCard({
  tlds,
  resolverDir,
  resolverContent,
  saving,
  onInstallResolvers,
  onAddTld,
  onRemoveTld,
}: DnsTldsCardProps) {
  const [input, setInput] = useState('');
  const [invalid, setInvalid] = useState(false);

  const needsInstall = tlds.some(
    (row) =>
      row.resolver.state === 'missing' || row.resolver.state === 'foreign' || row.resolver.state === 'stale',
  );

  const install = async () => {
    const foreign = tlds.filter((row) => row.resolver.state === 'foreign').map((row) => `.${row.tld}`);
    if (
      foreign.length > 0 &&
      !(await askUser({
        title: t('dns.overwriteConfirm'),
        body: t('dns.overwriteConfirmBody', { tlds: foreign.join(', ') }),
        action: t('dns.installResolvers'),
        danger: true,
      }))
    )
      return;
    await onInstallResolvers();
  };

  const submit = (e: FormEvent) => {
    e.preventDefault();
    const tld = normalizeTld(input);
    if (tld === 'local' || !TLD_RE.test(tld)) {
      setInvalid(true);
      return;
    }
    setInvalid(false);
    void onAddTld(tld).then((ok) => {
      if (ok) setInput('');
    });
  };

  const remove = async (tld: string) => {
    const agreed = await askUser({
      title: t('dns.removeConfirm', { tld }),
      body: t('dns.removeConfirmBody'),
      action: t('dns.remove'),
      danger: true,
    });
    if (agreed) await onRemoveTld(tld);
  };

  return (
    <Card title={t('dns.tldsTitle')} description={t('dns.tldsHint', { dir: resolverDir })}>
      <ul className={styles.list}>
        {tlds.map((row) => (
          <li key={row.tld}>
            <div className={styles.rowMain}>
              <span className={styles.rowTld}>.{row.tld}</span>
              <Badge tone={badgeTone[row.resolver.state]}>{t(`dns.state.${row.resolver.state}`)}</Badge>
              <span className={styles.rowSpacer} />
              <Button size="sm" variant="ghost" onClick={() => void remove(row.tld)} disabled={saving}>
                {t('dns.remove')}
              </Button>
            </div>
            {row.resolver.state === 'foreign' ? (
              <div className={styles.foreign}>
                <p className={styles.hint}>{t('dns.foreignHint')}</p>
                <pre className={styles.pre}>{row.resolver.content}</pre>
              </div>
            ) : null}
            {row.resolver.state === 'stale' ? (
              <div className={styles.foreign}>
                <p className={styles.hint}>{t('dns.staleHint', { port: row.resolver.port })}</p>
              </div>
            ) : null}
          </li>
        ))}
      </ul>
      <div className={styles.resolver}>
        <p className={styles.hint}>{t('dns.resolverContent')}</p>
        <pre className={styles.pre}>{resolverContent}</pre>
      </div>
      {needsInstall ? (
        <div className={styles.actions}>
          <Button variant="primary" onClick={() => void install()} disabled={saving} loading={saving}>
            {t('dns.installResolvers')}
          </Button>
        </div>
      ) : null}
      <form className={`${styles.addTld} ${styles.inline}`} onSubmit={submit}>
        <Field
          label={t('dns.addTldLabel')}
          htmlFor="dns-newTld"
          layout="stack"
          error={invalid ? t('dns.tldInvalid') : undefined}
        >
          <input
            id="dns-newTld"
            className={styles.input}
            placeholder={t('dns.addTldPlaceholder')}
            value={input}
            onChange={(e) => {
              setInput(e.target.value);
              setInvalid(false);
            }}
          />
        </Field>
        <Button type="submit" disabled={saving}>
          {t('dns.addTld')}
        </Button>
      </form>
    </Card>
  );
}
