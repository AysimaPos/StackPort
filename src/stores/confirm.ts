import { create } from 'zustand';

export interface Question {
  /** The question itself. */
  title: string;
  /** What the user should know before answering. */
  body?: string;
  /** The label of the button that says yes: what it does, never just "OK". */
  action: string;
  /** Something is lost for good, or stops working. */
  danger?: boolean;
}

interface ConfirmState {
  question: Question | null;
  ask: (question: Question) => Promise<boolean>;
  answer: (yes: boolean) => void;
}

let settle: ((yes: boolean) => void) | null = null;

/** The one question on screen; `ConfirmHost` shows it. */
export const useConfirm = create<ConfirmState>()((set) => ({
  question: null,
  ask: (question) => {
    settle?.(false);
    return new Promise<boolean>((resolve) => {
      settle = resolve;
      set({ question });
    });
  },
  answer: (yes) => {
    const done = settle;
    settle = null;
    set({ question: null });
    done?.(yes);
  },
}));

/** Resolves to true only when the user agreed. Never `window.confirm`: in the real window
 *  tauri-plugin-dialog turns that into an async function, and `!promise` is always false. */
export const askUser = (question: Question): Promise<boolean> => useConfirm.getState().ask(question);
