// The text size from the keyboard, in the desktop app and an installed web app: Cmd (Ctrl elsewhere) with +, − or 0
// steps the same sizes Settings offers and says the new one. In a browser tab those keys are the browser's own zoom, and
// with the keyboard in a Terminal they are the Terminal's: both are left alone. Offered only where the hub offers the
// Appearance choices, so there is a screen to put it back from.

import { stepText } from "./device";

export interface ZoomPress {
  key: string;
  metaKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
  defaultPrevented?: boolean;
  isComposing?: boolean;
}

/** Which way a press steps the text: 1 larger, -1 smaller, 0 back to 100%; null, not such a press. */
export function zoomOf(e: ZoomPress, apple: boolean): -1 | 0 | 1 | null {
  if (e.defaultPrevented || e.isComposing || e.altKey) return null;
  if (apple ? !e.metaKey || e.ctrlKey : !e.ctrlKey || e.metaKey) return null;
  // `=` is the + key unshifted, `_` the − key shifted: a layout may need Shift for either.
  if (e.key === "+" || e.key === "=") return 1;
  if (e.key === "-" || e.key === "_") return -1;
  return e.key === "0" ? 0 : null;
}

/** Whether the keyboard is in a Terminal, whose own these keys are. */
export const inTerminal = (at: Element | null | undefined): boolean => !!at?.closest?.(".xterm, .tm-view");

export interface ZoomActs {
  offered(): boolean;
  now(): number;
  set(percent: number): void;
  say(percent: number): void;
}

/** Listens for the keys on the window; returns the way out. */
export function installTextKeys(win: Pick<Window, "addEventListener" | "removeEventListener">, focused: () => Element | null, apple: boolean, acts: ZoomActs): () => void {
  const on = (ev: Event): void => {
    const e = ev as KeyboardEvent;
    const dir = zoomOf(e, apple);
    if (dir === null || inTerminal(focused()) || !acts.offered()) return;
    // The page's own zoom never moves as well, at the ends too.
    e.preventDefault();
    const next = stepText(acts.now(), dir);
    if (next !== acts.now()) acts.set(next);
    acts.say(next);
  };
  win.addEventListener("keydown", on);
  return () => win.removeEventListener("keydown", on);
}
