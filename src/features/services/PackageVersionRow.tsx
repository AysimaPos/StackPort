import { Badge } from '../../components/Badge/Badge';
import { Button } from '../../components/Button/Button';
import { t } from '../../i18n';
import type { CatalogVersion } from '../../types';
import styles from './PackageVersionRow.module.css';
import { UninstallQuestion } from './UninstallQuestion';

interface PackageVersionRowProps {
  packageId: string;
  version: CatalogVersion;
  /** Installing this one replaces an installed version of the same series. */
  isUpdate: boolean;
  loading: boolean;
  disabled: boolean;
  confirming: boolean;
  onConfirming: (open: boolean) => void;
  onInstall: () => void;
  onUninstall: (purgeData: boolean) => void;
}

/** Version, state, marks, action: the same four columns in every package, so they line up. */
export function PackageVersionRow({
  packageId,
  version: v,
  isUpdate,
  loading,
  disabled,
  confirming,
  onConfirming,
  onInstall,
  onUninstall,
}: PackageVersionRowProps) {
  return (
    <li className={styles.row}>
      <span className={styles.version}>{v.version}</span>
      <span className={styles.state}>
        {v.installed && !v.replacedBy ? <Badge tone="ok">{t('common.installed')}</Badge> : null}
        {v.installed && v.replacedBy ? <Badge>{t('services.oldVersion')}</Badge> : null}
      </span>
      <span className={styles.marks}>
        {isUpdate ? <Badge tone="info">{t('updates.title')}</Badge> : null}
        {v.isDefault ? <Badge tone="info">{t('common.default')}</Badge> : null}
        {v.lts ? <Badge tone="neutral">{t('services.lts')}</Badge> : null}
      </span>
      <span className={styles.action}>
        {v.installed ? (
          <Button
            size="sm"
            variant="ghost"
            disabled={disabled}
            aria-expanded={confirming}
            onClick={() => onConfirming(!confirming)}
          >
            {t('common.uninstall')}
          </Button>
        ) : v.replacedBy ? (
          <span className={styles.unused}>{t('services.notUsed', { version: v.replacedBy })}</span>
        ) : (
          <Button size="sm" variant="tinted" loading={loading} disabled={disabled} onClick={onInstall}>
            {isUpdate ? t('updates.update') : t('common.install')}
          </Button>
        )}
      </span>
      {confirming ? (
        <UninstallQuestion
          packageId={packageId}
          keepsData={v.sharesData}
          disabled={disabled}
          onCancel={() => onConfirming(false)}
          onConfirm={(purge) => {
            onUninstall(purge);
            onConfirming(false);
          }}
        />
      ) : null}
    </li>
  );
}
