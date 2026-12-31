// ⌘N on a Mac, an iPad or an iPhone with a keyboard; Ctrl+N elsewhere: a new thread (a new discussion in a project),
// from anywhere in the app, the focus in a thread's composer too. Pure, so a test needs no page: the listener is
// App.tsx's.
//
// A browser tab keeps ⌘N / Ctrl+N for a new window of its own and never hands it to the page; the desktop app, an
// installed PWA and the iPad app do, and there it is ours.

import { letterIs } from "./letterIs";

/** Where the shortcut's modifier is ⌘: macOS, iPadOS (which says "Macintosh" / "MacIntel") and iOS. */
export function isApplePlatform(nav?: { platform?: string; userAgent?: string } | null): boolean {
  const n = nav === undefined ? (typeof navigator === "undefined" ? null : navigator) : nav;
  if (!n) return false;
  const apple = /mac|iphone|ipad|ipod/i;
  return apple.test(n.platform ?? "") || apple.test(n.userAgent ?? "");
}

/** The parts of a key press the shortcut reads (a `KeyboardEvent` is one). */
export interface ShortcutKey {
  metaKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  key: string;
  code?: string;
  isComposing?: boolean;
  repeat?: boolean;
  defaultPrevented?: boolean;
}

/**
 * Whether a key press is New thread: N with ⌘ alone on an Apple device (Ctrl+N stays the text fields' line down there,
 * as in Emacs), with Ctrl or ⌘ alone elsewhere. Never with Shift or Alt (⌘⇧N and ⌘⌥N are other things'), never a held
 * key's repeats, never a press an input method is composing with or one something has already taken.
 */
export function isNewThreadShortcut(e: ShortcutKey, apple: boolean): boolean {
  if (e.defaultPrevented || e.isComposing || e.repeat || e.altKey || e.shiftKey) return false;
  // Dvorak's B, Colemak's K and bépo's "'" sit where QWERTY's N is: never New thread.
  if (!letterIs(e, "n")) return false;
  if (apple) return e.metaKey && !e.ctrlKey;
  return (e.ctrlKey || e.metaKey) && !(e.ctrlKey && e.metaKey);
}

/** A window open over the app (a dialog, Search, a confirm): New thread would open behind it, so it waits. */
export const BLOCKING_DIALOG = 'dialog[open], [role="dialog"], [role="alertdialog"]';

export function hasBlockingDialog(doc?: { querySelector?: (s: string) => unknown } | null): boolean {
  const d = doc === undefined ? (typeof document === "undefined" ? null : document) : doc;
  if (!d || typeof d.querySelector !== "function") return false;
  return !!d.querySelector(BLOCKING_DIALOG);
}

/** The new discussion's pane. */
export const FRESH_PANE = ".th.fresh";

/** The words of the new discussion's composer (the fresh pane's): its editor, or a plain field where it has one. */
export const FRESH_COMPOSER = '.th.fresh .cmp [contenteditable="true"], .th.fresh .cmp textarea';

/** Puts the focus in the new discussion's words, when they are drawn. Says whether it found them. */
export function focusFreshComposer(doc?: { querySelector?: (s: string) => { focus?: (opts?: { preventScroll?: boolean }) => void } | null } | null): boolean {
  const d = doc === undefined ? (typeof document === "undefined" ? null : (document as unknown as { querySelector: (s: string) => { focus?: () => void } | null })) : doc;
  if (!d || typeof d.querySelector !== "function") return false;
  const el = d.querySelector(FRESH_COMPOSER);
  if (!el || typeof el.focus !== "function") return false;
  el.focus({ preventScroll: true });
  return true;
}

/** How many frames `focusWhenDrawn` waits for the new discussion's composer after the first try (about a second). */
export const FOCUS_FRAMES = 60;

/** What `focusWhenDrawn` reads and calls: the page's, or a test's. */
export interface FocusWhenDrawn {
  /** The screen is still New thread. */
  isNew: () => boolean;
  /** Puts the focus in the new discussion's words; says whether it is there now. */
  focus: () => boolean;
  /** Nothing has the focus (the page): no one's field, menu or button. */
  isBodyFocused: () => boolean;
  raf: (cb: () => void) => number;
  cancelRaf: (id: number) => void;
}

/**
 * After ⌘N: the new discussion's words take the focus, at once or on one of the next `FOCUS_FRAMES` frames as its pane
 * is drawn. It stops once the focus is there, once the member has put it anywhere else, or once the screen is another.
 * Says how to call it off (another ⌘N, the app going).
 */
export function focusWhenDrawn(o: FocusWhenDrawn): () => void {
  let pending: number | null = null;
  let stopped = false;
  const step = (tries: number) => {
    pending = null;
    if (stopped || !o.isBodyFocused() || !o.isNew()) return;
    if (o.focus()) return;
    if (tries >= FOCUS_FRAMES) return;
    pending = o.raf(() => step(tries + 1));
  };
  step(0);
  return () => {
    stopped = true;
    if (pending !== null) o.cancelRaf(pending);
    pending = null;
  };
}

/**
 * After ⌘N has moved to New thread. Where the composer takes the focus itself as it is drawn (`selfFocus`: a mouse's or
 * a trackpad's screen, `mayAutoFocusPointer` in thread/Composer.tsx), it is left to: it marks that focus as given on its
 * own (`data-autofocused`), so a reload by itself or What's New does not wait on it, and focused here first, inside the
 * key press, it never would be. A touch screen's composer (an iPad with a keyboard) never takes it itself, so it is put
 * there at once or on one of the next frames (`focusWhenDrawn`). Says how to call that off, when there is one.
 */
export function focusAfterNew(selfFocus: boolean, o: FocusWhenDrawn): (() => void) | undefined {
  return selfFocus ? undefined : focusWhenDrawn(o);
}
