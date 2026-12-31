import { useEffect, type Dispatch, type SetStateAction } from 'react';

/** ⌘K opens and closes the palette from anywhere, except over a dialog: what it asks comes first. */
export function usePaletteShortcut(setOpen: Dispatch<SetStateAction<boolean>>): void {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!e.metaKey || e.shiftKey || e.altKey || e.ctrlKey || e.key.toLowerCase() !== 'k') return;
      e.preventDefault();
      if (document.querySelector('[role="dialog"]:not([data-palette])')) return;
      setOpen((open) => !open);
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [setOpen]);
}
