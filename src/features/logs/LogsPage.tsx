import { useEffect, useRef, useState } from 'react';
import { Button } from '../../components/Button/Button';
import { EmptyState } from '../../components/EmptyState/EmptyState';
import { PageHeader } from '../../components/PageHeader/PageHeader';
import { hasMessage, t } from '../../i18n';
import { ipc } from '../../lib/ipc';
import { useLogsStore } from '../../stores/logs';
import { notifyError, useToasts } from '../../stores/toasts';
import type { LogSource } from '../../types';
import styles from './LogsPage.module.css';

const POLL_MS = 1000;
/** Ceiling for the backed-off interval: a quiet file costs one read every five seconds. */
const POLL_MAX_MS = 5000;
/** How many reads must come back empty before the interval doubles. */
const EMPTY_READS_BEFORE_BACKOFF = 5;

/**
 * What a poll would have to move for the file to count as alive: the read offset, or the text
 * the pane shows. A rotated or cleared file changes both, which is a change too — the backoff
 * is about files that say nothing, not about files that shrank.
 */
const readMark = (): string => {
  const { nextOffset, text } = useLogsStore.getState();
  return `${nextOffset}:${text.length}`;
};

/** Backend group ids (`nginx`, `php-fpm`, `app`) as a heading; unknown ones stay as they are. */
const groupLabel = (group: string): string => {
  const key = `logs.group.${group}`;
  return hasMessage(key) ? t(key) : group;
};

/** Translated source label when the backend's `labelKey` has one; otherwise its raw `label`. */
const sourceLabel = (s: LogSource): string => {
  const key = `logs.source.${s.labelKey}`;
  return hasMessage(key) ? t(key, { series: s.series ?? '', name: s.label }).trim() : s.label;
};

export function LogsPage() {
  const sources = useLogsStore((s) => s.sources);
  const selectedId = useLogsStore((s) => s.selectedId);
  const text = useLogsStore((s) => s.text);
  const truncated = useLogsStore((s) => s.truncated);
  const follow = useLogsStore((s) => s.follow);
  const { loadSources, select, poll, clear, setFollow } = useLogsStore.getState();
  const push = useToasts((s) => s.push);
  const [confirming, setConfirming] = useState(false);
  const pane = useRef<HTMLPreElement>(null);
  const [pollMs, setPollMs] = useState(POLL_MS);
  const emptyReads = useRef(0);
  // Closing StackPort's window hides it instead of quitting, so "hidden" is where this app
  // spends most of its life — and a hidden window may not read a file every second forever.
  const [visible, setVisible] = useState(() => document.visibilityState !== 'hidden');
  // The reveal button needs the source's path, but selection is keyed by id — a site's
  // `laravel.log` lives outside the StackPort root and only the id is stable across a reload.
  const selectedSource = sources.find((s) => s.id === selectedId) ?? null;

  useEffect(() => {
    loadSources().catch(notifyError);
  }, [loadSources]);

  // Arming "Temizle" on one source and clicking another used to leave a primed "Evet" over a
  // different file — one more click and the wrong log was emptied.
  useEffect(() => {
    setConfirming(false);
    // A newly picked source starts fast again: the backoff belongs to the file that went quiet.
    emptyReads.current = 0;
    setPollMs(POLL_MS);
  }, [selectedId]);

  useEffect(() => {
    const onVisibility = () => setVisible(document.visibilityState !== 'hidden');
    document.addEventListener('visibilitychange', onVisibility);
    return () => document.removeEventListener('visibilitychange', onVisibility);
  }, []);

  useEffect(() => {
    if (!follow || !selectedId || !visible) return;
    let inFlight = false;
    const timer = window.setInterval(() => {
      // A log that reads slower than the interval would otherwise queue one request per tick.
      if (inFlight) return;
      inFlight = true;
      const before = readMark();
      void poll()
        .then(() => {
          if (readMark() !== before) {
            emptyReads.current = 0;
            setPollMs(POLL_MS);
            return;
          }
          emptyReads.current += 1;
          if (emptyReads.current < EMPTY_READS_BEFORE_BACKOFF) return;
          // Five reads brought nothing: halve the cost, up to the ceiling. `setPollMs` re-runs
          // this effect, which is what replaces the interval with the slower one.
          emptyReads.current = 0;
          setPollMs((ms) => Math.min(ms * 2, POLL_MAX_MS));
        })
        .catch(notifyError)
        .finally(() => {
          inFlight = false;
        });
    }, pollMs);
    return () => window.clearInterval(timer);
  }, [follow, selectedId, visible, pollMs, poll]);

  useEffect(() => {
    if (follow && pane.current) pane.current.scrollTop = pane.current.scrollHeight;
  }, [text, follow]);

  const groups = Array.from(new Set(sources.map((s) => s.group)));

  return (
    <div className={styles.page}>
      <PageHeader title={t('logs.title')} description={t('logs.description')} />
      <div className={styles.layout}>
        <nav className={styles.sources} aria-label={t('logs.sources')}>
          {groups.map((group) => (
            <div key={group}>
              <h3 className={styles.group}>{groupLabel(group)}</h3>
              <ul>
                {sources
                  .filter((s) => s.group === group)
                  .map((s) => (
                    <li key={s.id}>
                      <button
                        type="button"
                        className={s.id === selectedId ? `${styles.source} ${styles.active}` : styles.source}
                        onClick={() => void select(s.id).catch(notifyError)}
                      >
                        {sourceLabel(s)}
                      </button>
                    </li>
                  ))}
              </ul>
            </div>
          ))}
        </nav>
        <section className={styles.viewer}>
          {selectedId ? (
            <>
              <div className={styles.toolbar}>
                <label className={styles.follow}>
                  <input type="checkbox" checked={follow} onChange={(e) => setFollow(e.target.checked)} />{' '}
                  {t('logs.follow')}
                </label>
                {truncated ? <span className={styles.note}>{t('logs.truncated')}</span> : null}
                <span className={styles.spacer} />
                <Button
                  size="sm"
                  variant="ghost"
                  onClick={() => selectedSource && void ipc.systemReveal(selectedSource.path).catch(notifyError)}
                >
                  {t('logs.reveal')}
                </Button>
                {confirming ? (
                  <>
                    <span className={styles.note}>{t('logs.clearConfirm')}</span>
                    <Button
                      size="sm"
                      variant="danger"
                      onClick={() => {
                        setConfirming(false);
                        void clear()
                          .then(() => push({ tone: 'ok', title: t('toast.logsCleared') }))
                          .catch(notifyError);
                      }}
                    >
                      {t('common.yes')}
                    </Button>
                    <Button size="sm" variant="ghost" onClick={() => setConfirming(false)}>
                      {t('common.no')}
                    </Button>
                  </>
                ) : (
                  <Button size="sm" variant="ghost" onClick={() => setConfirming(true)}>
                    {t('logs.clear')}
                  </Button>
                )}
              </div>
              <pre ref={pane} className={styles.pane}>
                {text.length === 0 ? t('logs.empty') : text}
              </pre>
            </>
          ) : (
            <EmptyState title={t('logs.pick')} />
          )}
        </section>
      </div>
    </div>
  );
}
