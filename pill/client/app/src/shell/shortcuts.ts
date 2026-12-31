// The app's hardware keyboard shortcuts beyond Back/Forward (`navKeys.ts`) and New thread (`newShortcut.ts`), and the one
// door the iPad app's own key commands come in by (`pill:shortcut`, `MainViewController.swift`):
//
// - ⌘1–⌘9 (Ctrl+1–9 off Apple devices): the 1st–9th project, in the rail's order (archived ones are not on the rail).
//   The focus in a composer too: a digit with ⌘ is never text. Out of range: nothing, and the key left alone.
// - ⌘, (Ctrl+, off Apple devices) Settings; on Apple devices alone ⌘⇧H Home · ⌘⇧I Inbox · ⌘⇧F Files (elsewhere
//   Ctrl+Shift+I is the browser's developer tools, Ctrl+Shift+H and F other things'). The focus in a composer too (a
//   desktop's composer takes the focus as its screen opens, and none of these keys means anything to text); an editor
//   that owns one (Slides' ⌘⇧H Replace) hears it first and takes it (`defaultPrevented`), so it is left to it.
// - A held shortcut steps once: its repeats are absorbed (never the browser's Home, Settings or second tab) until the
//   key is let go.
// - `pill:shortcut`: a `CustomEvent` whose `detail` names one action of a fixed list (`SHORTCUT_ACTIONS`), and for
//   `project` a slot 1–9. Anything else is dropped. An action named is pressed as its own chord (`chordFor`), on what has
//   the focus, so whatever would hear the real key hears it first: an Office editor's own ⌘\ or ⌘⇧H, then the app's
//   listener for it (this module's, navKeys', Search's ⌘K, New thread's ⌘N, the sidebar's ⌘\), each with its own guards.
//
// The iPad app's key commands (the Hold-⌘ list) and the web view's own keydown can both see one press. Whichever comes
// first runs; the other, for the same action within `DEDUPE_MS`, is dropped (`createDedupe`): a native command after a
// key the page heard is ignored, and a key the page hears after a native command that something took is stopped before
// any listener.
//
// Never while the app is covered (`paused`: the first sync, the App lock), nor under a sheet, dialog, menu or popover.
// Pure over what it is handed, so the tests read it with no page.

import { letterIs } from "./letterIs";
import { deepActive, navKeyBlocked, navKeyOf } from "./navKeys";
import { hasBlockingDialog, isNewThreadShortcut } from "./newShortcut";
import { isToggleShortcut } from "./sidebarResize";

/** What the iPad app may ask for, and nothing more. */
export const SHORTCUT_ACTIONS = ["project", "back", "forward", "search", "new", "sidebar", "home", "inbox", "files", "settings"] as const;
export type ShortcutAction = (typeof SHORTCUT_ACTIONS)[number];

/** One shortcut: an action, and for `project` its 1-based slot on the rail. */
export interface Shortcut {
  action: ShortcutAction;
  index?: number;
}

/** The window inside which one press seen twice (the native command and the page's keydown) runs once. */
export const DEDUPE_MS = 80;

/** The bridge's event name: `window.dispatchEvent(new CustomEvent("pill:shortcut", { detail }))`. */
export const SHORTCUT_EVENT = "pill:shortcut";

/** The parts of a key press read here (a `KeyboardEvent` is one). */
export interface KeyPress {
  key: string;
  code?: string;
  metaKey: boolean;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  repeat?: boolean;
  isComposing?: boolean;
  keyCode?: number;
  defaultPrevented?: boolean;
}

/** The modifier alone: ⌘ on an Apple device, Ctrl elsewhere; never both, never Alt. */
function modAlone(e: KeyPress, apple: boolean): boolean {
  if (e.altKey) return false;
  return apple ? e.metaKey && !e.ctrlKey : e.ctrlKey && !e.metaKey;
}

/** A key that is not the app's to read: composed by an input method, or already someone else's. */
function taken(e: KeyPress): boolean {
  return !!(e.defaultPrevented || e.isComposing || e.keyCode === 229);
}

/** The digit 1–9 a key press is (by the character, or by the key's place for a layout whose digits need Shift). */
function digitOf(e: KeyPress): number | null {
  if (/^[1-9]$/.test(e.key)) return Number(e.key);
  const m = /^Digit([1-9])$/.exec(e.code ?? "");
  return m ? Number(m[1]) : null;
}

/** Which of this module's shortcuts a chord is, a held key's repeat included: ⌘1–9, ⌘, and (Apple) ⌘⇧H / ⌘⇧I / ⌘⇧F. */
function chordOf(e: KeyPress, apple: boolean): Shortcut | null {
  if (taken(e) || !modAlone(e, apple)) return null;
  if (!e.shiftKey) {
    const d = digitOf(e);
    if (d !== null) return { action: "project", index: d };
    if (e.key === "," || e.code === "Comma") return { action: "settings" };
    return null;
  }
  if (!apple) return null;
  if (letterIs(e, "h")) return { action: "home" };
  if (letterIs(e, "i")) return { action: "inbox" };
  if (letterIs(e, "f")) return { action: "files" };
  return null;
}

/** The shortcuts this module answers from the page's own keys, a first press only (never a held key's repeat). */
export function shortcutOf(e: KeyPress, apple: boolean): Shortcut | null {
  return e.repeat ? null : chordOf(e, apple);
}

/**
 * Which bridged action a key the page heard stands for, its other listeners' included (⌘[ / ⌘] `navKeys`, ⌘K Search,
 * ⌘N New thread, ⌘\ the sidebar): what a native command for the same press is checked against. Reads each field by
 * name (a `KeyboardEvent`'s are getters on its prototype, which a spread would lose).
 */
export function pressedAction(e: KeyPress, apple: boolean): Shortcut | null {
  const own = shortcutOf(e, apple);
  if (own) return own;
  if (e.repeat || taken(e)) return null;
  const nav = navKeyOf({ key: e.key, code: e.code ?? "", metaKey: e.metaKey, ctrlKey: e.ctrlKey, altKey: e.altKey, shiftKey: e.shiftKey, defaultPrevented: !!e.defaultPrevented, isComposing: e.isComposing, keyCode: e.keyCode, repeat: e.repeat });
  if (nav) return { action: nav };
  if (isNewThreadShortcut({ key: e.key, code: e.code, metaKey: e.metaKey, ctrlKey: e.ctrlKey, altKey: e.altKey, shiftKey: e.shiftKey, isComposing: e.isComposing, repeat: e.repeat, defaultPrevented: e.defaultPrevented }, apple)) return { action: "new" };
  if (isSearchShortcut(e)) return { action: "search" };
  if (!e.shiftKey && !e.altKey && (e.metaKey || e.ctrlKey)) {
    if (isToggleShortcut({ key: e.key, code: e.code, metaKey: e.metaKey, ctrlKey: e.ctrlKey }, false)) return { action: "sidebar" };
  }
  return null;
}

/**
 * What a `pill:shortcut` event's `detail` asks for, read against the fixed list: an action named there, and for
 * `project` an integer slot 1–9. Anything else (another action, a slot out of range, a string, extra keys aside) is null.
 */
export function parseShortcut(detail: unknown): Shortcut | null {
  if (!detail || typeof detail !== "object") return null;
  const d = detail as { action?: unknown; index?: unknown };
  if (typeof d.action !== "string" || !(SHORTCUT_ACTIONS as readonly string[]).includes(d.action)) return null;
  const action = d.action as ShortcutAction;
  if (action !== "project") return { action };
  const i = d.index;
  return typeof i === "number" && Number.isInteger(i) && i >= 1 && i <= 9 ? { action, index: i } : null;
}

/** A key press as `KeyboardEvent`'s constructor takes it. */
export interface ChordInit {
  key: string;
  code: string;
  metaKey: boolean;
  ctrlKey: boolean;
  shiftKey: boolean;
  altKey: false;
  bubbles: true;
  cancelable: true;
  composed: true;
}

/**
 * The chord a bridged action is pressed as. Back, Forward, Home, Inbox and Files are ⌘ chords (navKeys reads ⌘[ / ⌘]
 * with ⌘ alone; the Shift chords are Apple's only, and the bridge is the iPad app's); a project, Settings, Search, New
 * thread and the sidebar take the platform's modifier, as their listeners read it.
 */
export function chordFor(s: Shortcut, apple: boolean): ChordInit {
  const mod = (cmd: boolean) => ({ metaKey: cmd, ctrlKey: !cmd });
  const base = { altKey: false as const, bubbles: true as const, cancelable: true as const, composed: true as const };
  const shift = (letter: string) => ({ key: letter.toUpperCase(), code: `Key${letter.toUpperCase()}`, ...mod(true), shiftKey: true, ...base });
  switch (s.action) {
    case "project":
      return { key: String(s.index), code: `Digit${s.index}`, ...mod(apple), shiftKey: false, ...base };
    case "back":
      return { key: "[", code: "BracketLeft", ...mod(true), shiftKey: false, ...base };
    case "forward":
      return { key: "]", code: "BracketRight", ...mod(true), shiftKey: false, ...base };
    case "search":
      return { key: "k", code: "KeyK", ...mod(apple), shiftKey: false, ...base };
    case "new":
      return { key: "n", code: "KeyN", ...mod(apple), shiftKey: false, ...base };
    case "sidebar":
      return { key: "\\", code: "Backslash", ...mod(apple), shiftKey: false, ...base };
    case "settings":
      return { key: ",", code: "Comma", ...mod(apple), shiftKey: false, ...base };
    case "home":
      return shift("h");
    case "inbox":
      return shift("i");
    case "files":
      return shift("f");
  }
}

/** The project in a 1-based slot of the rail (the open projects, in their order), or null past its end. */
export function projectAt(projects: readonly { id: string; state?: unknown }[], index: number): string | null {
  if (!Number.isInteger(index) || index < 1) return null;
  const open = projects.filter((p) => p.state !== "archived");
  return open[index - 1]?.id ?? null;
}

const keyOf = (s: Shortcut) => `${s.action}:${s.index ?? ""}`;

/**
 * One press, run once: `mark` says a source ran it at `now()`; `recent` whether the same action ran within `ms`.
 * Each source asks before it runs and marks once it has.
 */
export function createDedupe(now: () => number, ms = DEDUPE_MS): { mark: (s: Shortcut) => void; recent: (s: Shortcut) => boolean } {
  const at = new Map<string, number>();
  return {
    mark: (s) => void at.set(keyOf(s), now()),
    recent: (s) => {
      const t = at.get(keyOf(s));
      return t !== undefined && now() - t < ms;
    },
  };
}

type Doc = Pick<Document, "querySelectorAll"> & { activeElement?: Element | null; body?: Element | null; querySelector?: (s: string) => unknown };

/**
 * Whether this module's shortcuts are held back now: a sheet, dialog, menu or popover over the screen, a non-modal
 * dialog (`[role="dialog"]`: a PDF form field's sheet) included. Never for typing: a digit, ⌘, or a ⌘⇧ letter is
 * never text.
 */
export function shortcutBlocked(doc: Doc): boolean {
  // `navKeyBlocked` reads typing (the target, else the focus) and every overlay together: with neither handed, only
  // the overlays.
  if (navKeyBlocked(null, { querySelectorAll: doc.querySelectorAll.bind(doc), activeElement: null })) return true;
  return hasBlockingDialog(doc as { querySelector?: (s: string) => unknown });
}

/** What the shortcuts call on the app. */
export interface ShortcutActs {
  /** The open projects in the rail's order (`useModel().projects`, archived among them: dropped here). */
  projects: () => readonly { id: string; state?: unknown }[];
  /** Opens a project's list. */
  openProject: (id: string) => void;
  home: () => void;
  inbox: () => void;
  files: () => void;
  settings: () => void;
  /** The app is covered (the first sync, the App lock) and takes no key. */
  paused: () => boolean;
  /** ⌘ (an Apple device) or Ctrl. */
  apple: boolean;
  now?: () => number;
  /** A key press to dispatch (the page's own `KeyboardEvent`; a test's stand-in). */
  keyEvent?: (init: ChordInit) => Event;
}

/** Runs one of this module's shortcuts on the app; whether it did anything (a slot past the rail's end does nothing). */
export function runShortcut(s: Shortcut, acts: ShortcutActs): boolean {
  switch (s.action) {
    case "project": {
      const id = projectAt(acts.projects(), s.index ?? 0);
      if (!id) return false;
      acts.openProject(id);
      return true;
    }
    case "home":
      return (acts.home(), true);
    case "inbox":
      return (acts.inbox(), true);
    case "files":
      return (acts.files(), true);
    case "settings":
      return (acts.settings(), true);
    default:
      return false;
  }
}

type Win = Pick<Window, "addEventListener" | "removeEventListener" | "dispatchEvent">;

/**
 * Listens on `win` for the keys (bubbling, so a screen's own handler of the same key takes it first) and for the
 * bridge's `pill:shortcut`, with a capture-phase watch that keeps one press from running twice. Says how to stop.
 */
export function installAppShortcuts(win: Win, doc: Doc, acts: ShortcutActs): () => void {
  const now = acts.now ?? (() => (typeof performance !== "undefined" ? performance.now() : Date.now()));
  const keyEvent = acts.keyEvent ?? ((init: ChordInit) => new KeyboardEvent("keydown", init));
  // Two ledgers: what the page heard (a native command for it is dropped) and what the native side had taken (the
  // page's key for it is stopped).
  const heard = createDedupe(now);
  const ran = createDedupe(now);
  // The shortcut whose first press the app took: its repeats are absorbed until the key is let go.
  let held: string | null = null;
  // Before any listener: a real key for an action the native side just had taken is stopped whole; otherwise noted.
  const watch = (e: KeyboardEvent) => {
    // Only the member's own keys: the bridge's replayed chords pass untouched.
    if ((e as { isTrusted?: boolean }).isTrusted === false) return;
    const s = pressedAction(e, acts.apple);
    if (!s) return;
    if (ran.recent(s)) {
      e.preventDefault();
      e.stopImmediatePropagation();
      return;
    }
    heard.mark(s);
  };
  const onKey = (e: KeyboardEvent) => {
    const s = chordOf(e, acts.apple);
    if (!s) return;
    if (e.repeat) {
      if (held === keyOf(s)) e.preventDefault();
      return;
    }
    held = null;
    if (acts.paused() || shortcutBlocked(doc)) return;
    if (runShortcut(s, acts)) {
      held = keyOf(s);
      e.preventDefault();
    }
  };
  const letGo = () => void (held = null);
  // A native command: pressed as its chord on what has the focus, so an editor that owns the chord, then the app's own
  // listener for it, hear it as they would the real key. Noted as run only once something took it.
  const onBridge = (e: Event) => {
    const s = parseShortcut((e as CustomEvent).detail);
    if (!s || acts.paused()) return;
    if (heard.recent(s) || ran.recent(s)) return;
    const ev = keyEvent(chordFor(s, acts.apple));
    const target = (deepActive(doc) ?? doc.body ?? null) as { dispatchEvent?: (e: Event) => boolean } | null;
    if (target && typeof target.dispatchEvent === "function") target.dispatchEvent(ev);
    else win.dispatchEvent(ev);
    if (ev.defaultPrevented) ran.mark(s);
  };
  win.addEventListener("keydown", watch as EventListener, true);
  win.addEventListener("keydown", onKey as EventListener);
  win.addEventListener("keyup", letGo);
  win.addEventListener("blur", letGo);
  win.addEventListener(SHORTCUT_EVENT, onBridge);
  return () => {
    win.removeEventListener("keydown", watch as EventListener, true);
    win.removeEventListener("keydown", onKey as EventListener);
    win.removeEventListener("keyup", letGo);
    win.removeEventListener("blur", letGo);
    win.removeEventListener(SHORTCUT_EVENT, onBridge);
  };
}

/** Search's key: ⌘K, or Ctrl+K (on every device, as ever), with no Shift nor Alt; K as `letterIs` reads it. */
export function isSearchShortcut(e: KeyPress): boolean {
  return !e.shiftKey && !e.altKey && (e.metaKey || e.ctrlKey) && letterIs(e, "k");
}

/** A toggle the keyboard opens and closes (Search's ⌘K, the sidebar's ⌘\). */
export interface HoldToggle {
  /** Whether the press is the toggle's key, its own guards read (the sidebar's: never while typing). */
  match: (e: KeyPress) => boolean;
  /** Whether the app takes the key now; false (the first sync's screen over the app, a phone) leaves it to the browser. */
  ready?: () => boolean;
  toggle: () => void;
}

/**
 * A toggle's key held down toggles once (no flicker, open-closed-open as the key repeats): its repeats are absorbed (never
 * the browser's own Ctrl+K on top) until the key is let go (`letGo`: a key up, the window losing the focus). A press
 * something nearer already took (`defaultPrevented`: an editor's own ⌘K or ⌘\), or one an input method is composing, is
 * left alone, as navKeys and the app's other shortcuts leave it.
 */
export function holdToggle(spec: HoldToggle): { key: (e: KeyPress & { preventDefault: () => void }) => void; letGo: () => void; held: () => boolean } {
  // Whether the hold's first press was the app's.
  let held = false;
  const ready = () => spec.ready?.() ?? true;
  return {
    key(e) {
      if (taken(e) || !spec.match(e)) return;
      if (e.repeat) {
        if (held && ready()) e.preventDefault();
        return;
      }
      held = false;
      if (!ready()) return;
      held = true;
      e.preventDefault();
      spec.toggle();
    },
    letGo: () => void (held = false),
    held: () => held,
  };
}

/** Listens on `win` for a toggle's key (bubbling, so a nearer handler takes it first), its hold let go on a key up or blur. Says how to stop. */
export function installHoldToggle(win: Pick<Window, "addEventListener" | "removeEventListener">, spec: HoldToggle): () => void {
  const t = holdToggle(spec);
  const onKey = (e: Event) => t.key(e as KeyboardEvent);
  win.addEventListener("keydown", onKey);
  win.addEventListener("keyup", t.letGo);
  win.addEventListener("blur", t.letGo);
  return () => {
    win.removeEventListener("keydown", onKey);
    win.removeEventListener("keyup", t.letGo);
    win.removeEventListener("blur", t.letGo);
  };
}
