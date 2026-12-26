// Native context menus (Wave N9c), the pure half: what a right click or a held finger lands on, when the app leaves the
// browser's own menu alone, where a menu and its submenu sit inside the window, how the keys walk it, and the long
// press's clock. No page, no store: `ContextMenu.tsx` draws, `ContextMenuHost.tsx` listens and wires the actions.

/** What a menu is opened on, innermost first: a chip inside a message is the chip's, a card inside a turn the card's. */
export type CtxKind = "entity" | "deliverable" | "thread" | "project" | "message" | "inbox";

/** The selectors each kind is found by, in the order they are tried (innermost first). */
export const CTX_TARGETS: ReadonlyArray<readonly [CtxKind, string]> = [
  ["entity", "[data-entity][data-kind]"],
  ["deliverable", "[data-deliverable]"],
  ["thread", "li.trw[data-row-id], li.swr[data-row-id], [data-thread-id]"],
  ["project", "button[data-project]"],
  ["message", "article.ag[data-k], article.me[data-k]"],
  // An Inbox row, an ask's or a notice's: the desktop's and the tablet's, the phone's, and Inbox History's.
  ["inbox", ".akr[data-ask], .mbi-face:is([data-ask], [data-notice]), .akno-face[data-notice], .ih-row:is([data-kind='ask'], [data-kind='notice'])[data-entry]"],
];

/** Where the browser's own menu, and a finger's own selection, always win: a field, a code block. */
export const NATIVE_ZONE = 'input, textarea, select, pre, code, [contenteditable]:not([contenteditable="false"])';

/** A row's own controls a held finger never opens a menu from: its actions, a swiped row's pills, its ellipsis. */
export const TOUCH_SKIP = ".ra, .sw-ta, .sw-act, .sw-more, .row-more, .tact, .cxm, .cxm-pv";

/**
 * Whether a held finger or pen may open this kind's menu. Never a message's, nor over the words of a file a notice shows
 * whole (`fileWords`): a hold there is the device's own way to select them. Nor an Inbox row's, whose swipe and press are
 * the finger's: what it opens has Copy ID. A chip or a card inside a message is its own kind (`findTarget`), and keeps its
 * hold.
 */
export function allowTouchHold(kind: CtxKind, fileWords = false): boolean {
  return kind !== "message" && kind !== "inbox" && !fileWords;
}

/** A file a notice shows whole: its own target, where a card is only the file's name and a crop of it. */
export const FILE_VIEW = ".akn-file";

/** What a file shows that has no words to select: a picture, a video. */
export const PICTURE = "img, canvas, video";

/**
 * Whether what was pressed can be selected, from the `user-select` of it and of each element round it, innermost first:
 * the first that says decides. Chrome and Safari hand it down themselves; Firefox answers "auto" for what is inside.
 */
export function selectable(userSelect: Iterable<string>): boolean {
  for (const v of userSelect) if (v && v !== "auto") return v !== "none";
  return true;
}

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

/**
 * Whether a `contextmenu` event itself says a finger sent it. Its pointer type decides where it has one: Chromium marks a
 * pen's long press `firesTouchEvents` too, so that is asked only of an event with none.
 */
export function saysTouch(e: { pointerType?: string; sourceCapabilities?: { firesTouchEvents?: boolean } | null }): boolean {
  return e.pointerType ? e.pointerType === "touch" : e.sourceCapabilities?.firesTouchEvents === true;
}

/** What a `contextmenu` event says about where it came from, and what was last pressed before it. */
export interface MenuFrom {
  /** The event itself says a finger sent it (`saysTouch`). */
  touch: boolean;
  /** The event's own pointer type; "" or none where it does not say. */
  pointerType?: string;
  button: number;
  x: number;
  y: number;
  /** The last press was a finger's, and how long ago (ms). */
  lastTouch: boolean;
  sinceTouch: number;
}

/**
 * Whether a finger's long press sent this menu, however long it was held. Where the event does not say, the last press
 * does: a finger's a moment ago, or a finger's at all when the menu is no right button's. One that says a pen or a mouse
 * is never a finger's, whatever was pressed last (a palm set down while a pen is held). A mouse or a trackpad presses
 * first, so the last press is then its own. A menu at no point (0, 0), as a script's is, is never a finger's.
 *
 * The keyboard's is told only by its type: Chrome says `mouse`, at the middle of what has the focus. Sent with no type, it
 * is at a point like any finger's. The host opens ours on the key itself (`isMenuKey`) and lets that event go before it
 * asks this.
 */
export function menuFromTouch(f: MenuFrom): boolean {
  if (f.touch) return true;
  if (f.pointerType || !f.lastTouch) return false;
  if (f.button !== 2 && f.x === 0 && f.y === 0) return false;
  return f.sinceTouch < 2000 || f.button !== 2;
}

/** How long after a pen lifts the menu its press sent may still come (ms): some systems send it on the lift. */
export const PEN_LIFT_MS = 500;

/**
 * Whether a menu may be the one a pen's press sent: it says a pen, or says nothing, and the pen is down (`lifted` null),
 * however long, or lifted a moment ago.
 */
export function menuFromPen(f: { pointerType?: string; lifted: number | null; now: number }): boolean {
  if (f.pointerType && f.pointerType !== "pen") return false;
  return f.lifted === null || f.now - f.lifted <= PEN_LIFT_MS;
}

/** Whether a new press ends what a pen's press left: any does, but a finger's (a palm) while the pen is still down. */
export function pressEndsPen(pointerType: string, lifted: number | null): boolean {
  return pointerType !== "touch" || lifted !== null;
}

// ── Placement ──────────────────────────────────────────────────────────────────────────────────────────────────────

/** The least room kept between a menu and the window's edge (px). */
export const INSET = 8;

export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

const clamp = (v: number, lo: number, hi: number) => (hi < lo ? lo : Math.min(hi, Math.max(lo, v)));

/**
 * A menu opened at a point: beside the pointer on the reading side (to the right, or the left in RTL), flipped to the
 * other side where it would leave the window, and held `inset` inside every edge. A menu taller than the window keeps
 * its top at the inset (it scrolls inside itself).
 */
export function placeAtPoint(p: { x: number; y: number; width: number; height: number; vw: number; vh: number; rtl?: boolean; inset?: number }): { left: number; top: number } {
  const inset = p.inset ?? INSET;
  let left = p.rtl ? p.x - p.width : p.x;
  if (!p.rtl && left + p.width > p.vw - inset) left = p.x - p.width;
  if (p.rtl && left < inset) left = p.x;
  let top = p.y;
  if (top + p.height > p.vh - inset) top = p.y - p.height;
  return { left: clamp(left, inset, p.vw - inset - p.width), top: clamp(top, inset, p.vh - inset - p.height) };
}

/**
 * A submenu beside the row that opens it: 2px clear of its trailing edge (right, or left in RTL), as the boards' submenus
 * are (the two share one tone, so only a gap holds them apart), on the other side where there is no room, its first row level with the parent's, and held inside the window.
 */
export function placeSubmenu(p: { parent: Box; width: number; height: number; vw: number; vh: number; rtl?: boolean; inset?: number; gap?: number }): { left: number; top: number; side: "start" | "end" } {
  const inset = p.inset ?? INSET;
  const gap = p.gap ?? 2;
  const after = p.parent.left + p.parent.width + gap;
  const before = p.parent.left - p.width - gap;
  const fitsAfter = after + p.width <= p.vw - inset;
  const fitsBefore = before >= inset;
  let left: number;
  let side: "start" | "end";
  if (!p.rtl) {
    side = fitsAfter || !fitsBefore ? "end" : "start";
    left = side === "end" ? after : before;
  } else {
    side = fitsBefore || !fitsAfter ? "end" : "start";
    left = side === "end" ? before : after;
  }
  const top = p.parent.top - 4;
  return { left: clamp(left, inset, p.vw - inset - p.width), top: clamp(top, inset, p.vh - inset - p.height), side };
}

/** Which side of the lifted preview the menu stands on. */
export type StackSide = "below" | "above";

/**
 * A held finger's preview and its menu, one column: as wide as `width` allows inside the window and its safe areas,
 * centred on what was held, or, where that is narrower than the column (a sidebar's row on a tablet), from its leading
 * edge (the right one in RTL: `rtl`), so it reaches back over what is before it only where the window's far edge holds it
 * there. The preview stands where the held thing stood; the menu goes below it, or above it where there is no room below.
 * Only where neither side has the room does the preview move, and then the shorter way.
 *
 * `pointY`: the finger. Something tall, or partly out of view, has no one spot of its own: its preview is centred on
 * the finger, inside the part of it on screen. `locked`: the side and the spot the column first took, for placing it
 * again (a submenu in the menu's place, a preview filled in later): the side stays, and the preview moves only as far
 * as a taller menu needs. With the side alone (the window's height changed: a keyboard going), the preview goes back
 * toward its spot on that side; the side is let go of only where the column cannot fit whole and the other side has
 * more room. `driftY`: how far (px, signed, at most 160) the preview had to leave its spot, for the column to start
 * from there; 0 when it stands on it.
 *
 * The menu, when the whole column cannot fit, is given what height is left (it scrolls), never under 88px. In a window
 * too short for that beside the preview (a phone on its side, its keyboard up) it stands over the preview: `overlaps`.
 * Heights are the elements' own, unscaled (`offsetHeight`), never read mid-animation.
 */
export function placeStack(p: {
  anchor: Box;
  previewHeight: number;
  menuHeight: number;
  width: number;
  vw: number;
  vh: number;
  pointY?: number;
  locked?: { side: StackSide; previewTop?: number };
  gap?: number;
  inset?: number;
  safeTop?: number;
  safeBottom?: number;
  safeLeft?: number;
  safeRight?: number;
  rtl?: boolean;
}): { left: number; width: number; previewTop: number; menuTop: number; menuMax: number; side: StackSide; overlaps: boolean; driftY: number } {
  const inset = p.inset ?? INSET;
  const left0 = inset + (p.safeLeft ?? 0);
  const right0 = p.vw - inset - (p.safeRight ?? 0);
  const width = Math.min(p.width, right0 - left0);
  const top0 = inset + (p.safeTop ?? 0);
  const bottom0 = p.vh - inset - (p.safeBottom ?? 0);
  const lead = p.rtl ? p.anchor.left + p.anchor.width - width : p.anchor.left;
  const left = clamp(p.anchor.width < width ? lead : p.anchor.left + p.anchor.width / 2 - width / 2, left0, right0 - width);

  const ph = p.previewHeight;
  const gap = ph > 0 ? (p.gap ?? 10) : 0;
  const total = ph + gap + p.menuHeight;

  // The preview's own spot, held inside the safe areas.
  const anchorBottom = p.anchor.top + p.anchor.height;
  let spot = p.anchor.top;
  if (p.pointY !== undefined && (p.anchor.height > Math.max(ph * 1.5, 160) || p.anchor.top < top0 || anchorBottom > bottom0)) {
    const visTop = Math.max(top0, p.anchor.top);
    const visBottom = Math.min(bottom0, anchorBottom);
    if (visBottom > visTop) spot = clamp(p.pointY - ph / 2, visTop, Math.max(visTop, visBottom - ph));
  }
  const maxTop = Math.max(top0, bottom0 - ph);
  spot = clamp(spot, top0, maxTop);

  // The lowest the preview can stand with the whole menu below it, and the highest with the whole menu above it.
  const belowMax = bottom0 - total;
  const aboveMin = top0 + p.menuHeight + gap;

  let side: StackSide;
  let previewTop: number;
  if (p.locked?.previewTop !== undefined) {
    side = p.locked.side;
    previewTop =
      side === "below"
        ? clamp(Math.min(p.locked.previewTop, Math.max(top0, belowMax)), top0, maxTop)
        : clamp(Math.max(p.locked.previewTop, Math.min(maxTop, aboveMin)), top0, maxTop);
  } else {
    const below = clamp(spot, top0, belowMax);
    const above = aboveMin <= maxTop ? clamp(spot, aboveMin, maxTop) : maxTop;
    const tight = total > bottom0 - top0;
    // How much more room there is over the spot than under it.
    const over = spot - gap - top0 - (bottom0 - (spot + ph + gap));
    if (p.locked && !(tight && (p.locked.side === "below" ? over > 0 : over < 0))) side = p.locked.side;
    else if (tight) side = over > 0 ? "above" : "below";
    else if (spot <= belowMax) side = "below";
    else if (spot >= aboveMin) side = "above";
    else side = Math.abs(spot - above) < Math.abs(spot - below) ? "above" : "below";
    previewTop = side === "below" ? below : above;
  }

  const menuMax = Math.max(88, side === "below" ? bottom0 - (previewTop + ph + gap) : previewTop - gap - top0);
  const menuH = Math.min(p.menuHeight, menuMax);
  // Inside the window on either side: over the preview, where 88px of menu has no room beside it.
  const menuTop = Math.max(top0, side === "below" ? Math.min(previewTop + ph + gap, bottom0 - menuH) : previewTop - gap - menuH);
  const overlaps = ph > 0 && (side === "above" ? menuTop + menuH > previewTop : menuTop < previewTop + ph);
  return { left, width, previewTop, menuTop, menuMax, side, overlaps, driftY: clamp(Math.round(spot - previewTop), -160, 160) };
}

// ── The keys ───────────────────────────────────────────────────────────────────────────────────────────────────────

/** A row as the keys see it: a rule is skipped, a dimmed row is skipped. */
export interface KeyRow {
  sep?: boolean;
  disabled?: boolean;
  label?: string;
}

const usable = (r: KeyRow | undefined) => !!r && !r.sep && !r.disabled;

/** The next row a key lands on, `dir` +1 down or -1 up, wrapping round; -1 when no row can take focus. */
export function step(rows: readonly KeyRow[], from: number, dir: 1 | -1): number {
  const n = rows.length;
  if (!rows.some(usable)) return -1;
  // From no row: Down lands on the first, Up on the last.
  let i = from < 0 || from >= n ? (dir === 1 ? -1 : n) : from;
  for (let k = 0; k < n; k++) {
    i = (((i + dir) % n) + n) % n;
    if (usable(rows[i])) return i;
  }
  return -1;
}

/** The first (or, `last`, the last) row a key can land on. */
export function edge(rows: readonly KeyRow[], last = false): number {
  if (last) {
    for (let i = rows.length - 1; i >= 0; i--) if (usable(rows[i])) return i;
    return -1;
  }
  return rows.findIndex(usable);
}

/** Typeahead: the next row after `from` whose label starts with what was typed (case aside), wrapping; -1 for none. */
export function typeahead(rows: readonly KeyRow[], from: number, typed: string): number {
  const t = typed.trim().toLowerCase();
  if (!t) return -1;
  const n = rows.length;
  for (let k = 1; k <= n; k++) {
    const i = (((from + k) % n) + n) % n;
    const r = rows[i];
    if (usable(r) && (r!.label ?? "").toLowerCase().startsWith(t)) return i;
  }
  return -1;
}

/** What an arrow across does in a menu: open the submenu or close it, mirrored in RTL; null for any other key. */
export function acrossKey(key: string, rtl: boolean): "open" | "close" | null {
  if (key !== "ArrowRight" && key !== "ArrowLeft") return null;
  const forward = rtl ? "ArrowLeft" : "ArrowRight";
  return key === forward ? "open" : "close";
}

/** Whether a key opens the context menu from the keyboard: the ContextMenu key, or Shift+F10. */
export function isMenuKey(e: { key: string; shiftKey?: boolean; ctrlKey?: boolean; metaKey?: boolean; altKey?: boolean }): boolean {
  if (e.ctrlKey || e.metaKey || e.altKey) return false;
  return e.key === "ContextMenu" || (e.key === "F10" && !!e.shiftKey);
}

// ── The held finger ────────────────────────────────────────────────────────────────────────────────────────────────

/** A held finger: the row gives a little at PRE_ARM_MS, the menu opens at COMMIT_MS, a move past MOVE_PX lets go. */
export const LONG_PRESS = { PRE_ARM_MS: 160, COMMIT_MS: 420, MOVE_PX: 10 } as const;

/** Whether a finger has gone far enough from where it came down to be a scroll or a swipe, not a hold. */
export function movedPast(dx: number, dy: number, px: number = LONG_PRESS.MOVE_PX): boolean {
  return dx * dx + dy * dy > px * px;
}

// ── Words ──────────────────────────────────────────────────────────────────────────────────────────────────────────

/** A short form of an id for a badge: its prefix and its last four characters (`thr_…7XK3`). */
export function shortId(id: string): string {
  const m = /^([a-z]+)_([0-9A-Za-z]+)$/.exec(id);
  if (!m) return id.length > 10 ? `${id.slice(0, 4)}…${id.slice(-4)}` : id;
  return `${m[1]}_…${m[2]!.slice(-4)}`;
}

/** A file's kind for its chip, from its name: `PDF`, `DOCX`; `File` with no extension. */
export function fileKind(name: string): string {
  const m = /\.([A-Za-z0-9]{1,6})$/.exec(name.trim());
  return m ? m[1]!.toUpperCase() : "File";
}

/** Words cut to `max` characters at a word's end, with an ellipsis when cut; whitespace runs made one space. */
export function excerpt(text: string, max = 280): string {
  const t = text.replace(/\s+/g, " ").trim();
  if (t.length <= max) return t;
  const cut = t.slice(0, max);
  const at = cut.lastIndexOf(" ");
  return `${(at > max * 0.6 ? cut.slice(0, at) : cut).replace(/[\s,.;:]+$/, "")}…`;
}
