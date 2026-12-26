// A selection's Cite and Add to vocabulary in the phone's own edit menu (beside Copy), in the iOS and Android apps: a
// menu of the page's would stand over the system's, or under it. The app shows what the page last said the words
// selected may do, so it is said on the selection's own event, never after a wait: the system's menu may open a moment
// later. Several selection menus can be on the page at once (a split pane, a thread behind a sheet); the one the words
// are in owns the menu, and what is pressed there goes to it alone.
//
// Nothing here runs in a browser or the desktop app (`platform.selectionMenu` is left out there), nor counts as shown in
// an app from before it: the page's own menu stays (`native()` is false until the app says it has the items).

import { createSignal } from "solid-js";
import { getPlatform } from "../platform";
import type { PlatformBridge, SelectionAction, SelectionActions, Unlisten } from "../platform";
import { activeField } from "../shell/viewport";

/** The words an action is for: the range as it was when they were last selected. */
export interface HeldSelection {
  range: Range;
  text: string;
}

/** A selection menu on the page. */
export interface SelectionOwner {
  within: () => HTMLElement | undefined;
  /** A part of it whose selections are its own (a pinned file's, noted on in place): nothing is offered there. */
  except?: () => string | undefined;
  /** What these words may do here; neither while the menu is busy with others (its cite box open). */
  offers: (text: string) => SelectionActions;
  act: (action: SelectionAction, held: HeldSelection) => void;
}

/** How long after the words are let go a press still counts: Android lets go of them as its menu closes. */
export const LET_GO_MS = 1_000;

/** Whether a selection starts or ends inside a part matching `part`. */
export const touchesPart = (range: Range, part: string | undefined): boolean =>
  !!part && [range.startContainer, range.endContainer].some((n) => ((n.nodeType === 1 ? n : n.parentElement) as Element | null)?.closest(part));

const NONE: SelectionActions = { cite: false, vocab: false };
const same = (a: SelectionActions | null, b: SelectionActions) => !!a && a.cite === b.cite && a.vocab === b.vocab;

type Page = Pick<Document, "addEventListener" | "removeEventListener" | "getSelection">;
interface Env {
  page: Page;
  menu: NonNullable<PlatformBridge["selectionMenu"]>;
  /** The app is back in front: it forgot what it was told as it left. */
  onResume: PlatformBridge["onResume"];
  field: () => Element | null;
  /** Calls back as an embedded view (an iframe) takes the focus (the page hears nothing of what is selected in it), and as the page has it again. */
  onFrame: (fn: (inside: boolean) => void) => Unlisten;
  now: () => number;
  said: (supported: boolean) => void;
}

/** The page's side of the system's edit menu, over the page and bridge given. */
export function createNativeSelection(env: Env) {
  const owners = new Set<SelectionOwner>();
  let current: { owner: SelectionOwner; held: HeldSelection } | null = null;
  let letGo: { owner: SelectionOwner; held: HeldSelection; at: number } | null = null;
  let told: SelectionActions | null = null;
  /** An embedded view has the focus: words still selected here are not the person's pick, until the page has the focus again or words on it are selected. */
  let framed = false;
  let stops: Unlisten[] = [];

  const tell = (next: SelectionActions) => {
    if (same(told, next)) return;
    told = next;
    void env.menu.setActions(next).then(env.said, () => env.said(false));
  };

  /** Whose the page's selection is, with its words; null for none, for words in a field, and outside every menu's place. */
  const find = (): typeof current => {
    const sel = env.page.getSelection();
    if (!sel || sel.isCollapsed || !sel.rangeCount) return null;
    const range = sel.getRangeAt(0);
    const at = range.commonAncestorContainer;
    let owner: SelectionOwner | null = null;
    let root: HTMLElement | undefined;
    for (const o of owners) {
      const r = o.within();
      // One inside another (an ask in a thread): the inner one's.
      if (r?.contains(at) && (!root || root.contains(r))) [owner, root] = [o, r];
    }
    if (!owner || touchesPart(range, owner.except?.())) return null;
    const el = (at.nodeType === 1 ? at : at.parentElement) as HTMLElement | null;
    const field = env.field();
    // A field's own selection is told as a range at the field, or in it where it is `contenteditable`.
    if (el?.isContentEditable || (field && range.intersectsNode(field))) return null;
    const text = sel.toString().trim();
    return text ? { owner, held: { range: range.cloneRange(), text } } : null;
  };

  const drop = () => {
    if (current) letGo = { ...current, at: env.now() };
    current = null;
    tell(NONE);
  };

  const read = () => {
    const next = framed ? null : find();
    if (!next) return drop();
    current = next;
    letGo = null;
    tell(next.owner.offers(next.held.text));
  };

  const changed = () => ((framed = false), read());

  const focused = () => env.field() && drop();

  const pressed = (action: SelectionAction) => {
    const to = current ?? (letGo && env.now() - letGo.at <= LET_GO_MS ? letGo : null);
    letGo = null;
    if (to?.owner.offers(to.held.text)[action]) to.owner.act(action, to.held);
  };

  const start = () => {
    env.page.addEventListener("selectionchange", changed);
    env.page.addEventListener("focusin", focused);
    stops = [
      () => env.page.removeEventListener("selectionchange", changed),
      () => env.page.removeEventListener("focusin", focused),
      env.menu.onAction(pressed),
      env.onFrame((inside) => {
        if (framed === inside) return;
        framed = inside;
        read();
        if (inside) letGo = null;
      }),
      env.onResume(() => {
        told = null;
        read();
      }),
    ];
    // Asked before anything is selected, so the first selection already knows whose menu it gets.
    read();
  };

  return {
    /** Puts a menu on the page; its undo takes it off, and its actions out of the system's menu. */
    join(owner: SelectionOwner): Unlisten {
      owners.add(owner);
      if (owners.size === 1) start();
      else read();
      return () => {
        if (!owners.delete(owner)) return;
        if (current?.owner === owner) current = null;
        if (letGo?.owner === owner) letGo = null;
        read();
        if (owners.size) return;
        for (const stop of stops) stop();
        stops = [];
      };
    },
  };
}

const [native, setNative] = createSignal(false, { ownedWrite: true });
let shared: ReturnType<typeof createNativeSelection> | null | undefined;

const registry = () => {
  if (shared !== undefined) return shared;
  const platform = getPlatform();
  const menu = platform.selectionMenu;
  return (shared = menu
    ? createNativeSelection({ page: document, menu, onResume: (fn) => platform.onResume(fn), field: activeField, onFrame, now: () => performance.now(), said: setNative })
    : null);
};

/** The window loses the focus to an iframe in it too, which is the active element by then. Not to anything else: the
 *  system's own menu or another app taking it must leave the offer be. */
const onFrame = (fn: (inside: boolean) => void): Unlisten => {
  const blurred = () => document.activeElement?.tagName === "IFRAME" && fn(true);
  const focused = () => fn(false);
  window.addEventListener("blur", blurred);
  window.addEventListener("focus", focused);
  return () => {
    window.removeEventListener("blur", blurred);
    window.removeEventListener("focus", focused);
  };
};

/** Whether the system's edit menu has the actions here: the app said so. */
export const nativeSelectionMenu = native;

/** Puts a selection menu's actions in the system's edit menu where the app can; its undo takes them out. */
export function joinNativeSelection(owner: SelectionOwner): Unlisten {
  return registry()?.join(owner) ?? (() => {});
}

/** The last press on the page was a finger's, or in the iOS and Android apps a pen's: what it selects, the system's own
 *  Copy and Paste menu stands beside. */
let finger = false;
if (typeof document !== "undefined") {
  document.addEventListener("pointerdown", (e) => (finger = e.pointerType === "touch" || (e.pointerType === "pen" && !!getPlatform().selectionMenu)), { capture: true, passive: true });
}
export const lastPressWasTouch = () => finger;
