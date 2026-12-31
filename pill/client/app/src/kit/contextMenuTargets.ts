// What a right click or a held finger lands on, and when the browser's own menu stands: the part of `contextMenuModel.ts`
// the app reads before the menu itself has come (`shell/ahead.ts`). No page, no store, and no import.

/** What a menu is opened on, innermost first: a chip inside a message is the chip's, a card inside a turn the card's. */
export type CtxKind = "entity" | "deliverable" | "thread" | "project" | "message" | "inbox" | "view";

/** The selectors each kind is found by, in the order they are tried (innermost first). */
export const CTX_TARGETS: ReadonlyArray<readonly [CtxKind, string]> = [
  ["entity", "[data-entity][data-kind]"],
  ["deliverable", "[data-deliverable]"],
  ["thread", "li.trw[data-row-id], li.swr[data-row-id], [data-thread-id]"],
  ["project", "button[data-project]"],
  ["message", "article.ag[data-k], article.me[data-k]"],
  // An Inbox row, an ask's or a notice's: the desktop's and the tablet's, the phone's, and Inbox History's.
  ["inbox", ".akr[data-ask], .mbi-face:is([data-ask], [data-notice]), .akno-face[data-notice], .ih-row:is([data-kind='ask'], [data-kind='notice'])[data-entry]"],
  // A View's row in the sidebar, where the hub offers what its menu has (views/SidebarSlot.tsx).
  ["view", "button[data-view][data-view-menu]"],
];

/** Where the browser's own menu, and a finger's own selection, always win: a field, a code block. */
export const NATIVE_ZONE = 'input, textarea, select, pre, code, [contenteditable]:not([contenteditable="false"])';

/** Inside a message or a card, a link keeps the browser's own menu (Open in new tab, Copy link address). */
export const LINK_ZONE = "a[href]";

/** Anything `closest` can be asked of: an Element in the page, a stand-in in a test. */
export interface Closest {
  closest(selector: string): Closest | null;
}

export interface CtxHit<E extends Closest = Closest> {
  kind: CtxKind;
  el: E;
}

/** The innermost target at `start`, or null where none of the kinds is. */
export function findTarget<E extends Closest>(start: E | null | undefined): CtxHit<E> | null {
  if (!start || typeof start.closest !== "function") return null;
  for (const [kind, sel] of CTX_TARGETS) {
    const el = start.closest(sel) as E | null;
    if (el) return { kind, el };
  }
  return null;
}

/** What the event says about whether the app may take the menu. */
export interface GuardFacts {
  /** Shift held: the browser's own menu (and DevTools' Inspect) on purpose. */
  shift: boolean;
  /** The press is in a field or code (`NATIVE_ZONE`). */
  native: boolean;
  /** Words are selected on the page. */
  selected: boolean;
  /** On a link inside a message or a card. */
  link?: boolean;
  /** Something else took the event already (a drag, a sweep). */
  taken?: boolean;
}

/** Whether the app's menu may stand in for the browser's: never with Shift, in a field or code, over a selection. */
export function mayHijack(f: GuardFacts): boolean {
  return !f.shift && !f.native && !f.selected && !f.link && !f.taken;
}
