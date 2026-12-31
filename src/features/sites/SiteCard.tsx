import { Badge, type BadgeTone } from '../../components/Badge/Badge';
import { Button } from '../../components/Button/Button';
import { t } from '../../i18n';
import { RENEW_SOON_DAYS } from './certs';
import { panelId } from './doctorPanelId';
import type { SiteView } from '../../types';
import styles from './SitesPage.module.css';

interface SiteCardProps {
  view: SiteView;
  /** A mutation is in flight somewhere on the page, or `sites.json` cannot be read right now:
   *  logs, the doctor, editing and removing all stay out of reach until it clears — the first two
   *  because they need a fresh read of the list to resolve this site. */
  busy: boolean;
  /** Opening the address in the browser only works while nginx is actually serving. */
  nginxRunning?: boolean;
  /** Whether the page is currently showing this card's doctor panel (Task 11 renders it). */
  doctorOpen?: boolean;
  onOpen: () => void;
  onReveal: () => void;
  onTerminal: () => void;
  onLogs: () => void;
  onDoctor: (id: string) => void;
  onEdit: () => void;
  onRemove: () => void;
}

export function SiteCard({
  view,
  busy,
  nginxRunning = true,
  doctorOpen = false,
  onOpen,
  onReveal,
  onTerminal,
  onLogs,
  onDoctor,
  onEdit,
  onRemove,
}: SiteCardProps) {
  const site = view.site;
  const days = view.certDaysLeft;
  const certTone: BadgeTone = days !== null && days < RENEW_SOON_DAYS ? 'warn' : 'neutral';
  return (
    <>
      <div className={styles.top}>
        <div className={styles.identity}>
          <h2 className={styles.name}>{site.name}</h2>
          {/* The address and `sites.open` are the same action, so they answer to the same rule:
              nothing to open while nginx is not serving. */}
          <button type="button" className={styles.url} disabled={!nginxRunning} onClick={onOpen}>
            {view.url}
          </button>
        </div>
        <Button disabled={!nginxRunning} onClick={onOpen}>
          {t('sites.open')}
        </Button>
      </div>
      <div className={styles.meta}>
        {/* What it is comes first in grey; only what needs a hand is coloured. */}
        {site.kind === 'php' ? null : <Badge>{t(`sites.kind.${site.kind}`)}</Badge>}
        {site.kind === 'static' ? null : (
          <Badge>{site.php === null ? t('sites.phpNone') : `PHP ${site.php}`}</Badge>
        )}
        <Badge>{t(site.ssl ? 'sites.ssl' : 'sites.noSsl')}</Badge>
        {site.forceHttps ? <Badge>{t('sites.forceHttps')}</Badge> : null}
        {days !== null ? <Badge tone={certTone}>{t('sites.certDays', { days })}</Badge> : null}
        {view.folderExists ? null : <Badge tone="danger">{t('sites.folderMissing')}</Badge>}
        {view.phpInstalled ? null : (
          <>
            <Badge tone="warn">{t('sites.phpMissing', { series: site.php ?? '' })}</Badge>
            {view.phpEffective ? (
              <Badge tone="info">{t('sites.phpFallback', { series: view.phpEffective })}</Badge>
            ) : null}
          </>
        )}
        <span className={styles.path}>{site.path}</span>
      </div>
      <div className={styles.actions}>
        <Button size="sm" variant="ghost" onClick={onReveal}>
          {t('sites.finder')}
        </Button>
        <Button size="sm" variant="ghost" onClick={onTerminal}>
          {t('sites.terminal')}
        </Button>
        <Button size="sm" variant="ghost" disabled={busy} onClick={onLogs}>
          {t('sites.logs')}
        </Button>
        <Button
          size="sm"
          variant="ghost"
          disabled={busy}
          aria-expanded={doctorOpen}
          // Only while the panel is really on screen: `aria-controls` pointing at nothing is
          // worse than none at all.
          aria-controls={doctorOpen ? panelId(site.id) : undefined}
          onClick={() => onDoctor(site.id)}
        >
          {t('sites.doctor')}
        </Button>
        <span className={styles.spacer} />
        <Button size="sm" variant="ghost" disabled={busy} onClick={onEdit}>
          {t('sites.edit')}
        </Button>
        <Button size="sm" variant="ghost" disabled={busy} onClick={onRemove}>
          {t('sites.remove')}
        </Button>
      </div>
    </>
  );
}
