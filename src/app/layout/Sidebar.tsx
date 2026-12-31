import type { MouseEvent } from 'react';
import { NavLink, useLocation, useNavigate } from 'react-router';
import { Icon } from '../../components/Icon/Icon';
import { ProgressBar } from '../../components/ProgressBar/ProgressBar';
import { StatusDot } from '../../components/StatusDot/StatusDot';
import { t } from '../../i18n';
import { hasUnsavedChanges } from '../../stores/dirty';
import { activeJobs, useJobsStore } from '../../stores/jobs';
import { newsCount, usePackagesStore } from '../../stores/packages';
import { useServiceList } from '../../stores/services';
import { mayLeavePage } from '../leaveGuard';
import { familyState, navigation } from '../navigation';
import styles from './Sidebar.module.css';

interface SidebarProps {
  onToggleJobs: () => void;
  onOpenPalette: () => void;
}

export function Sidebar({ onToggleJobs, onOpenPalette }: SidebarProps) {
  const running = useJobsStore((s) => activeJobs(s).length);
  const job = useJobsStore((s) => activeJobs(s)[0]);
  const news = usePackagesStore((s) => newsCount(s.catalog));
  const services = useServiceList();
  const here = useLocation().pathname;
  const navigate = useNavigate();
  const link = ({ isActive }: { isActive: boolean }) =>
    isActive ? `${styles.link} ${styles.active}` : styles.link;
  // Preserve editor drafts when moving between sections; the current link never navigates away.
  const guard = (to: string) => (e: MouseEvent<HTMLAnchorElement>) => {
    if (to === here || !hasUnsavedChanges()) return;
    // The answer comes later than the click, so the link is held and followed by hand.
    e.preventDefault();
    void mayLeavePage().then((ok) => (ok ? navigate(to) : undefined));
  };
  return (
    <nav className={styles.sidebar} aria-label={t('nav.main')}>
      <div className={styles.dragArea} data-tauri-drag-region />
      <button type="button" className={styles.search} onClick={onOpenPalette} aria-label={t('palette.title')}>
        <Icon name="search" size={15} />
        <span>{t('palette.open')}</span>
        <kbd>⌘K</kbd>
      </button>
      <div className={styles.navigation}>
        {navigation.map((group) => (
          <div className={styles.group} key={group.title}>
            <p className={styles.groupTitle}>{t(group.title)}</p>
            <ul className={styles.list}>
              {group.links.map((item) => {
                const state = item.service ? familyState(services, item.service) : null;
                return (
                  <li key={item.to}>
                    <NavLink to={item.to} end={item.to === '/'} className={link} onClick={guard(item.to)}>
                      <Icon name={item.icon} size={17} />
                      <span>{t(item.label)}</span>
                      {state ? (
                        <>
                          {' '}
                          <span className={styles.state}>
                            <StatusDot state={state} />
                          </span>
                          <span className={styles.hidden}>{t(`services.state.${state}`)}</span>
                        </>
                      ) : null}
                      {item.to === '/services' && news > 0 ? (
                        <>
                          {' '}
                          <span className={styles.count}>{news}</span>{' '}
                          <span className={styles.hidden}>{t('nav.newVersions')}</span>
                        </>
                      ) : null}
                    </NavLink>
                  </li>
                );
              })}
            </ul>
          </div>
        ))}
      </div>
      <div className={styles.footer}>
        <button type="button" className={styles.jobs} onClick={onToggleJobs} aria-label={t('nav.jobs')}>
          <span className={styles.jobsHead}>
            <Icon name="download" size={16} />
            <span className={styles.jobsTitle}>{job ? job.title : t('nav.jobs')}</span>
            {running > 1 ? <span className={styles.count}>{running}</span> : null}
          </span>
        </button>
        {job ? <ProgressBar value={job.progress} label={job.title} /> : null}
      </div>
    </nav>
  );
}
