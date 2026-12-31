import { useEffect, useRef, type RefObject } from 'react';
import { Compartment, EditorState } from '@codemirror/state';
import { EditorView, drawSelection, highlightActiveLine, keymap, lineNumbers } from '@codemirror/view';
import { defaultKeymap, history, historyKeymap } from '@codemirror/commands';
import { StreamLanguage, syntaxHighlighting } from '@codemirror/language';
import { nginx } from '@codemirror/legacy-modes/mode/nginx';
import { properties } from '@codemirror/legacy-modes/mode/properties';
import { classHighlighter } from '@lezer/highlight';

export type EditorLanguage = 'nginx' | 'ini';

const languageOf = (language: EditorLanguage) =>
  StreamLanguage.define(language === 'nginx' ? nginx : properties);

const readOnlyOf = (readOnly: boolean) => [EditorState.readOnly.of(readOnly), EditorView.editable.of(!readOnly)];

interface Options {
  value: string;
  language: EditorLanguage;
  readOnly: boolean;
  onChange: (value: string) => void;
}

/** What the view is built from, captured on the mount render and never read again after it. */
interface Initial {
  value: string;
  language: EditorLanguage;
  readOnly: boolean;
}

/**
 * A compartment built on first use instead of on every render. `useRef(new Compartment())`
 * constructs one each time the component renders and throws all but the first away — free on
 * one render, not free on a page that re-renders while the user types.
 */
const boxOf = (box: RefObject<Compartment | null>): Compartment => (box.current ??= new Compartment());

/**
 * One CodeMirror view per mounted host. The view is created once; the language and the
 * read-only flag are swapped through compartments, `value` changes replace the document, and
 * `onChange` is read through a ref so a new callback identity never rebuilds the editor.
 *
 * Contract: the caller must pass a synchronous local draft as `value` (state that changes on
 * every keystroke, in lockstep with `onChange`), or remount the editor through `key` when the
 * underlying file changes. Never pass an async-validated echo (e.g. the last value confirmed by
 * a backend round-trip) — because `value` changes replace the document unconditionally, a stale
 * `value` arriving after the user kept typing would blow away their in-progress edit.
 */
export function useCodeMirror(host: RefObject<HTMLDivElement | null>, options: Options): void {
  const { value, language, readOnly, onChange } = options;
  const view = useRef<EditorView | null>(null);
  const onChangeRef = useRef(onChange);
  onChangeRef.current = onChange;
  const initialBox = useRef<Initial | null>(null);
  const initial = (initialBox.current ??= { value, language, readOnly });
  const languageBox = useRef<Compartment | null>(null);
  const readOnlyBox = useRef<Compartment | null>(null);

  useEffect(() => {
    if (!host.current) return undefined;
    const state = EditorState.create({
      doc: initial.value,
      extensions: [
        lineNumbers(),
        highlightActiveLine(),
        drawSelection(),
        history(),
        // No indentWithTab: Tab must move focus to the next control, not insert whitespace
        // (keyboard accessibility for users who don't use the mouse).
        keymap.of([...defaultKeymap, ...historyKeymap]),
        boxOf(languageBox).of(languageOf(initial.language)),
        // Class names instead of CodeMirror's own fixed colours, which are unreadable on dark:
        // CodeEditor.module.css gives the `tok-*` classes their token colours.
        syntaxHighlighting(classHighlighter),
        boxOf(readOnlyBox).of(readOnlyOf(initial.readOnly)),
        EditorView.updateListener.of((update) => {
          if (update.docChanged) onChangeRef.current(update.state.doc.toString());
        }),
      ],
    });
    const created = new EditorView({ state, parent: host.current });
    view.current = created;
    return () => {
      created.destroy();
      view.current = null;
    };
  }, [host, initial]);

  useEffect(() => {
    const current = view.current;
    if (!current) return;
    const doc = current.state.doc.toString();
    if (doc !== value) current.dispatch({ changes: { from: 0, to: doc.length, insert: value } });
  }, [value]);

  useEffect(() => {
    view.current?.dispatch({ effects: boxOf(languageBox).reconfigure(languageOf(language)) });
  }, [language]);

  useEffect(() => {
    view.current?.dispatch({ effects: boxOf(readOnlyBox).reconfigure(readOnlyOf(readOnly)) });
  }, [readOnly]);
}
