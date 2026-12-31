import { useEffect, useRef, type KeyboardEvent } from 'react';
import { tabId } from './tabPanel';
import styles from './Tabs.module.css';

export interface TabItem {
  id: string;
  label: string;
}

interface TabsProps {
  items: TabItem[];
  selected: string | null;
  onSelect: (id: string) => void;
  label: string;
  /** The id of the element that renders the selected tab's content; give that element
   *  `tabPanelProps(panelId, selected)` so both halves of the pattern agree. */
  panelId: string;
}

export function Tabs({ items, selected, onSelect, label, panelId }: TabsProps) {
  const root = useRef<HTMLDivElement | null>(null);
  const buttons = useRef(new Map<string, HTMLButtonElement>());

  // WAI-ARIA roving-tabindex pattern: move DOM focus to the newly selected tab, but only when
  // focus is already inside the tablist. Without that check, mounting (or a selection change
  // driven from elsewhere, e.g. after a save) would steal focus from wherever the user is.
  useEffect(() => {
    if (!selected) return;
    const container = root.current;
    if (!container || !container.contains(document.activeElement)) return;
    buttons.current.get(selected)?.focus();
  }, [selected]);

  const onKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    if (items.length === 0) return;
    const index = items.findIndex((item) => item.id === selected);
    let nextIndex: number | null = null;
    if (e.key === 'ArrowRight') nextIndex = index < 0 ? 0 : (index + 1) % items.length;
    else if (e.key === 'ArrowLeft') nextIndex = index < 0 ? 0 : (index - 1 + items.length) % items.length;
    else if (e.key === 'Home') nextIndex = 0;
    else if (e.key === 'End') nextIndex = items.length - 1;
    else return;
    const next = items[nextIndex];
    if (!next) return;
    onSelect(next.id);
    e.preventDefault();
  };

  return (
    <div ref={root} role="tablist" aria-label={label} className={styles.tabs} onKeyDown={onKeyDown}>
      {items.map((item) => {
        const active = item.id === selected;
        return (
          <button
            key={item.id}
            ref={(el) => {
              if (el) buttons.current.set(item.id, el);
              else buttons.current.delete(item.id);
            }}
            type="button"
            role="tab"
            id={tabId(panelId, item.id)}
            aria-controls={panelId}
            aria-selected={active}
            tabIndex={active ? 0 : -1}
            className={active ? `${styles.tab} ${styles.active}` : styles.tab}
            onClick={() => onSelect(item.id)}
          >
            {item.label}
          </button>
        );
      })}
    </div>
  );
}
