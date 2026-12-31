import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { createPortal } from 'react-dom';
import { useLocation, useNavigate } from 'react-router';
import { Icon } from '../../components/Icon/Icon';
import { t } from '../../i18n';
import { ipc } from '../../lib/ipc';
import { runServiceAction } from '../../stores/serviceActions';
import { useServiceList } from '../../stores/services';
import { useSitesStore } from '../../stores/sites';
import { reportError } from '../../stores/toasts';
import { mayLeavePage } from '../leaveGuard';
import { matchCommands, paletteCommands, type Command, type CommandGroup } from './commands';
import styles from './CommandPalette.module.css';

const LIST_ID = 'palette-list';
const optionId = (command: Command) => `palette-${command.id}`;
const groups: CommandGroup[] = ['pages', 'sites', 'services'];

/** Every page, site and service one keystroke away. Mounted only while it is open. */
export function CommandPalette({ onClose }: { onClose: () => void }) {
  const [query, setQuery] = useState('');
  const [active, setActive] = useState(0);
  const services = useServiceList();
  const sites = useSitesStore((s) => s.view);
  const navigate = useNavigate();
  const here = useLocation().pathname;
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);

  const found = useMemo(
    () => matchCommands(paletteCommands({ services, sites }), query),
    [services, sites, query],
  );
  const current = found[Math.min(active, found.length - 1)];

  useEffect(() => {
    const opener = document.activeElement;
    input.current?.focus();
    // Best effort: without the list the palette still has its pages and services, and the Sites
    // page is where a broken sites.json is explained.
    useSitesStore.getState().load().catch(() => undefined);
    return () => {
      if (opener instanceof HTMLElement && opener.isConnected) opener.focus();
    };
  }, []);

  useEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView?.({ block: 'nearest' });
  }, [current]);

  const run = (command: Command) => {
    const { action } = command;
    onClose();
    if (action.type === 'open') void ipc.systemOpenUrl(action.url).catch(reportError);
    else if (action.type === 'service') void runServiceAction(action.id, action.verb);
    else if (action.to !== here) void mayLeavePage().then((ok) => (ok ? navigate(action.to) : undefined));
  };

  const onKeyDown = (e: KeyboardEvent) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    if (step && found.length > 0) {
      e.preventDefault();
      const from = current ? found.indexOf(current) : 0;
      setActive((from + step + found.length) % found.length);
    } else if (e.key === 'Enter' && !e.nativeEvent.isComposing) {
      e.preventDefault();
      if (current) run(current);
    } else if (e.key === 'Escape') {
      e.stopPropagation();
      onClose();
    } else if (e.key === 'Tab') {
      // The field is the only stop: the list is walked with the arrows.
      e.preventDefault();
    }
  };

  return createPortal(
    <div className={styles.backdrop} onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div
        className={styles.palette}
        role="dialog"
        aria-modal="true"
        aria-label={t('palette.title')}
        data-palette
        onKeyDown={onKeyDown}
      >
        <div className={styles.field}>
          <Icon name="search" size={18} />
          <input
            ref={input}
            role="combobox"
            aria-label={t('palette.title')}
            aria-expanded="true"
            aria-controls={LIST_ID}
            aria-activedescendant={current ? optionId(current) : undefined}
            aria-autocomplete="list"
            autoComplete="off"
            spellCheck={false}
            placeholder={t('palette.placeholder')}
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setActive(0);
            }}
          />
        </div>
        <div
          className={styles.results}
          id={LIST_ID}
          role="listbox"
          aria-label={t('palette.results')}
          ref={list}
          // Keep the keyboard in the field while the mouse is used on the list.
          onMouseDown={(e) => e.preventDefault()}
        >
          {groups.map((group) => {
            const items = found.filter((command) => command.group === group);
            if (items.length === 0) return null;
            return (
              <div role="group" aria-label={t(`palette.${group}`)} key={group}>
                <p className={styles.group} aria-hidden="true">
                  {t(`palette.${group}`)}
                </p>
                {items.map((command) => (
                  <div
                    key={command.id}
                    id={optionId(command)}
                    role="option"
                    aria-selected={command === current}
                    className={styles.option}
                    onMouseMove={() => setActive(found.indexOf(command))}
                    onClick={() => run(command)}
                  >
                    <span className={`${styles.sign} ${command.hue ? styles[command.hue] : ''}`}>
                      <Icon name={command.icon} size={16} />
                    </span>
                    <span className={styles.title}>{command.title}</span>
                    {command.detail ? <span className={styles.detail}>{command.detail}</span> : null}
                  </div>
                ))}
              </div>
            );
          })}
        </div>
        {found.length === 0 ? (
          <p className={styles.empty} role="status">
            {t('palette.empty', { query })}
          </p>
        ) : null}
        <footer className={styles.keys} aria-hidden="true">
          <span>
            <kbd>↑</kbd>
            <kbd>↓</kbd>
            {t('palette.move')}
          </span>
          <span>
            <kbd>↵</kbd>
            {t('palette.run')}
          </span>
          <span>
            <kbd>esc</kbd>
            {t('palette.leave')}
          </span>
        </footer>
      </div>
    </div>,
    document.body,
  );
}
