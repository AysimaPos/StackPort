import { useId, useState } from 'react';
import { serviceHue } from '../../components/ServiceTile/serviceHue';
import hues from '../../components/ServiceTile/serviceHue.module.css';
import { ServiceTile } from '../../components/ServiceTile/ServiceTile';
import { t } from '../../i18n';
import { displayName } from '../../lib/names';
import type { CatalogEntry, PackageKind } from '../../types';
import styles from './PackageCard.module.css';
import { orderVersions } from './packageOrder';
import { PackageVersionRow } from './PackageVersionRow';

interface PackageCardProps {
  entry: CatalogEntry;
  /** The version of this package being installed or updated right now. */
  working?: string;
  onInstall: (version: string) => void;
  /** An install that also restarts the service running the version it replaces. */
  onUpdate: (version: string) => void;
  onUninstall: (version: string, purgeData: boolean) => void;
}

const kindLabel: Record<PackageKind, () => string> = {
  runtime: () => t('services.kindRuntime'),
  tool: () => t('services.kindTool'),
  webApp: () => t('services.kindWebApp'),
};

/** One package per line of the page: its header on the left in its own colour, its versions beside. */
export function PackageCard({ entry, working, onInstall, onUpdate, onUninstall }: PackageCardProps) {
  const [confirming, setConfirming] = useState<string | null>(null);
  const nameId = useId();
  const hue = serviceHue(entry.id);
  return (
    <section className={styles.card} aria-labelledby={nameId}>
      <header className={`${styles.header} ${hues[hue]}`}>
        <ServiceTile kind={hue} />
        <div className={styles.identity}>
          <h3 id={nameId} className={styles.name}>
            {displayName(entry)}
          </h3>
          <p className={styles.kind}>{kindLabel[entry.kind]()}</p>
        </div>
      </header>
      <ul className={styles.versions} aria-label={t('services.versions')}>
        {orderVersions(entry.versions).map((v) => {
          const isUpdate = entry.updates.some((u) => u.to === v.version);
          return (
            <PackageVersionRow
              key={v.version}
              packageId={entry.id}
              version={v}
              isUpdate={isUpdate}
              loading={working === v.version}
              disabled={!!working}
              confirming={confirming === v.version}
              onConfirming={(open) => setConfirming(open ? v.version : null)}
              onInstall={() => (isUpdate ? onUpdate(v.version) : onInstall(v.version))}
              onUninstall={(purge) => onUninstall(v.version, purge)}
            />
          );
        })}
      </ul>
    </section>
  );
}
