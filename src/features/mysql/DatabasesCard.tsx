import { useState } from 'react';
import { Badge } from '../../components/Badge/Badge';
import { Button } from '../../components/Button/Button';
import { Card } from '../../components/Card/Card';
import { Field } from '../../components/Field/Field';
import { ValidationOutput } from '../../components/ValidationOutput/ValidationOutput';
import { t } from '../../i18n';
import { formatBytes } from '../../lib/format';
import { askUser } from '../../stores/confirm';
import type { DatabaseInfo, ViewError } from '../../types';
import styles from './MysqlPage.module.css';

interface DatabasesCardProps {
  /** `null` while the backend cannot query the server: either mysqld is not running (see
   *  `running`), or it is running and the listing itself failed (see `databasesError`). */
  databases: DatabaseInfo[] | null;
  /** Whether mysqld is running right now — picks which explanation applies to a `null` list. */
  running: boolean;
  /** Set only when `running` is true and the listing failed; never carries raw details. */
  databasesError: ViewError | null;
  saving: boolean;
  onCreate: (name: string) => Promise<boolean>;
  onDrop: (name: string) => Promise<boolean>;
}

/** Mirrors the backend's database-name validation. */
const NAME_RE = /^[A-Za-z0-9_]{1,64}$/;

export function DatabasesCard({
  databases,
  running,
  databasesError,
  saving,
  onCreate,
  onDrop,
}: DatabasesCardProps) {
  const [name, setName] = useState('');
  const valid = NAME_RE.test(name);
  const create = () => {
    void onCreate(name).then((ok) => {
      if (ok) setName('');
    });
  };
  const drop = async (dbName: string) => {
    const agreed = await askUser({
      title: t('mysql.dropConfirm', { name: dbName }),
      body: t('mysql.dropConfirmBody'),
      action: t('mysql.dropDb'),
      danger: true,
    });
    if (agreed) await onDrop(dbName);
  };
  return (
    <Card title={t('mysql.databasesTitle')}>
      {databases === null ? (
        running && databasesError ? (
          <ValidationOutput
            title={t('mysql.dbListFailed')}
            message={databasesError.message}
            hint={databasesError.hint ?? undefined}
          />
        ) : (
          <p className={styles.hint}>{t('mysql.dbNeedsRunning')}</p>
        )
      ) : (
        <>
          <table className={styles.table}>
            <thead>
              <tr>
                <th>{t('mysql.dbName')}</th>
                <th>{t('mysql.dbSize')}</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {databases.map((db) => (
                <tr key={db.name}>
                  <td>
                    {db.name} {db.system ? <Badge>{t('mysql.dbSystem')}</Badge> : null}
                  </td>
                  <td>{formatBytes(db.sizeMb * 1024 * 1024)}</td>
                  <td>
                    {db.system ? null : (
                      <Button size="sm" variant="danger" disabled={saving} onClick={() => void drop(db.name)}>
                        {t('mysql.dropDb')}
                      </Button>
                    )}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
          <form
            className={styles.databaseForm}
            onSubmit={(e) => {
              e.preventDefault();
              if (valid) create();
            }}
            aria-label={t('mysql.databasesTitle')}
          >
            <Field label={t('mysql.newDbName')} htmlFor="mysql-newDbName" hint={t('mysql.dbNameHint')} layout="stack">
              <input
                id="mysql-newDbName"
                className={styles.input}
                pattern="[A-Za-z0-9_]{1,64}"
                value={name}
                onChange={(e) => setName(e.target.value)}
              />
            </Field>
            <Button type="submit" className={styles.create} disabled={!valid || saving}>
              {t('mysql.createDb')}
            </Button>
          </form>
        </>
      )}
    </Card>
  );
}
