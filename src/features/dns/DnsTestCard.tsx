import { useEffect, useState, type FormEvent } from 'react';
import { Badge } from '../../components/Badge/Badge';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { Field } from '../../components/Field/Field';
import { t } from '../../i18n';
import type { DnsTestResult, TldStatus } from '../../types';
import styles from './DnsPage.module.css';

interface DnsTestCardProps {
  tlds: TldStatus[];
  saving: boolean;
  test: DnsTestResult | null;
  onRunTest: (host: string) => Promise<void>;
}

export function DnsTestCard({ tlds, saving, test, onRunTest }: DnsTestCardProps) {
  const firstTld = tlds[0];
  const defaultHost = firstTld ? `stackport.${firstTld.tld}` : '';
  const [host, setHost] = useState(defaultHost);
  // The suggested host tracks the TLD list until the user types their own — once they have, later
  // suffix changes (adding or removing one) must not overwrite what they typed.
  const [touched, setTouched] = useState(false);

  useEffect(() => {
    if (!touched) setHost(defaultHost);
  }, [defaultHost, touched]);

  const submit = (e: FormEvent) => {
    e.preventDefault();
    void onRunTest(host);
  };

  return (
    <Card title={t('dns.testTitle')}>
      <form className={styles.inline} onSubmit={submit}>
        <Field label={t('dns.testHost')} htmlFor="dns-testHost" layout="stack">
          <input
            id="dns-testHost"
            className={styles.input}
            value={host}
            onChange={(e) => {
              setTouched(true);
              setHost(e.target.value);
            }}
          />
        </Field>
        <Button type="submit" disabled={saving} loading={saving}>
          {t('dns.testRun')}
        </Button>
      </form>
      {test ? (
        <div className={styles.result}>
          <dl className={styles.facts}>
            <dt>{t('dns.testServer')}</dt>
            <dd>
              <Badge tone={test.serverAnswers ? 'ok' : 'danger'}>
                {test.serverAnswers ? t('dns.yes') : t('dns.no')}
              </Badge>
            </dd>
            <dt>{t('dns.testSystem')}</dt>
            <dd>
              <Badge tone={test.systemResolves ? 'ok' : 'danger'}>
                {test.systemResolves ? t('dns.yes') : t('dns.no')}
              </Badge>
            </dd>
          </dl>
          {!test.serverAnswers ? (
            <p className={styles.hint}>{t('dns.testHintServer')}</p>
          ) : !test.systemResolves ? (
            <p className={styles.hint}>{t('dns.testHintResolver')}</p>
          ) : null}
        </div>
      ) : null}
      <p className={styles.note}>{t('dns.dohNote')}</p>
    </Card>
  );
}
