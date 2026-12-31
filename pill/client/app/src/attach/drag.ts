// Drag a thread, a discussion, a project, an outcome, a task or a View anywhere a reference can go: a
// composer attaches it, a project in the sidebar starts a discussion there
// with it, Home starts a thread with it. Nothing is ever moved. The same
// payload travels as plain words too, so a drop elsewhere reads sensibly.

import { PILL_MIME_PREFIX, REF_MIME, readRefPayload, refPayload } from "./format";
import type { PendingRef } from "./format";
import { refOwn, refSymbol, rememberTitle } from "./entities";
import { turns } from "../turns";
import { ownIconNode } from "../views/ViewIcon";

const escapeHtml = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

// The drag under way, as the page itself started it. WebKit (iPadOS Safari, a home-screen app) may leave a type of its
// own (`application/x-pill-*`) out of `dataTransfer.types` while it moves, or out of the drop, and strips
// `data-ui-tokens` from its `text/html`: what is dragged is then read from here. Forgotten as any drag starts (before
// its source puts its own), as one ends, and a task after any drop.
let activeDrag: { ref: PendingRef | null } | null = null;
let watching = false;
function watch(): void {
  if (watching || typeof window === "undefined") return;
  watching = true;
  window.addEventListener("dragstart", clearOwnDrag, true);
  window.addEventListener("dragend", clearOwnDrag);
  window.addEventListener("drop", () => setTimeout(clearOwnDrag, 0), true);
}

/** One of the page's own drags has started: a reference (`ref`), or a row being put in order (`null`). */
export function markOwnDrag(ref: PendingRef | null): void {
  watch();
  activeDrag = { ref };
}

/** The page's own drag is over: nothing is read from it any more. */
export function clearOwnDrag(): void {
  activeDrag = null;
}

/**
 * Puts a reference on a drag that has started: its own type, its name as plain words, and the composer's token in the
 * form `@ui-sdk`'s token input reads from a drop (`data-ui-tokens`), so it lands as a chip exactly where it falls.
 */
export function putRef(e: DragEvent, r: PendingRef): void {
  if (!e.dataTransfer) return;
  markOwnDrag(r);
  rememberTitle(r.id, r.title);
  e.dataTransfer.setData(REF_MIME, refPayload(r));
  e.dataTransfer.setData("text/plain", r.title || r.id);
  e.dataTransfer.setData("text/html", `<span data-ui-tokens="${escapeHtml(`[[pill:ref:${r.kind}:${r.id}]] `)}">${escapeHtml(r.title || r.id)}</span>`);
}

/** What a dragged row holds. */
export function dragProps(ref: () => PendingRef) {
  return {
    draggable: "true" as const,
    onDragStart: (e: DragEvent) => {
      if (!e.dataTransfer) return;
      e.dataTransfer.effectAllowed = "all";
      putRef(e, ref());
      document.documentElement.dataset.dragging = "ref";
    },
    onDragEnd: () => {
      delete document.documentElement.dataset.dragging;
      clearOwnDrag();
    },
  };
}

/** Where a press began on something of its own (a button, a link, a field): a drag is not the row's to start. */
export function onAction(target: EventTarget | null): boolean {
  return !!(target as Element | null)?.closest?.("button, a, input, textarea, select, [role='button'], [role='menuitem']");
}

/**
 * A heading that drags as a reference and still lets its words be selected: armed only on a plain press that is on
 * none of its actions while nothing is selected, and disarmed again when the press or the drag ends.
 */
export function armedDragProps(ref: () => PendingRef) {
  const drag = dragProps(ref);
  const disarm = (e: Event) => ((e.currentTarget as HTMLElement).draggable = false);
  return {
    onPointerDown: (e: PointerEvent) => {
      const el = e.currentTarget as HTMLElement;
      el.draggable = e.button === 0 && !e.altKey && e.detail < 2 && !onAction(e.target) && !getSelection()?.toString();
    },
    onPointerUp: disarm,
    // The press was taken away (a scroll, a menu): armed for no later one.
    onPointerCancel: disarm,
    onDragStart: (e: DragEvent) => {
      if (!(e.currentTarget as HTMLElement).draggable) return;
      drag.onDragStart(e);
    },
    onDragEnd: (e: DragEvent) => {
      drag.onDragEnd();
      disarm(e);
    },
  };
}

/**
 * For a text field that takes no references (a note, a routine's words): one of the app's own drags dropped there
 * is turned away, never pasted in as its words.
 */
export function refuseOurs() {
  const no = (e: DragEvent) => {
    if (!carriesOurs(e)) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = "none";
  };
  return { onDragOver: no, onDrop: no };
}

const typesOf = (e: DragEvent): string[] => (e.dataTransfer ? Array.from(e.dataTransfer.types) : []);

/**
 * The page's own drag, as this event may carry it: never one that brings files, which comes from outside the page (a
 * drag of the page's whose end was never heard, an iOS lift called off, would otherwise read a Finder drop as ours).
 */
const ownDrag = (e: DragEvent) => (typesOf(e).includes("Files") ? null : activeDrag);

/** Whether a drag carries a reference. */
export function carriesRef(e: DragEvent): boolean {
  return ownDrag(e)?.ref != null || typesOf(e).includes(REF_MIME);
}

/** Whether a drag is one of the app's own (a reference, or a row being put in order). */
export function carriesOurs(e: DragEvent): boolean {
  return ownDrag(e) !== null || typesOf(e).some((t) => t.startsWith(PILL_MIME_PREFIX));
}

/** The reference a drag carries: its own type where the browser hands it over (a drop), else the drag the page began. */
export function readRef(e: DragEvent): PendingRef | null {
  return readRefPayload(e.dataTransfer?.getData(REF_MIME) ?? "") ?? ownDrag(e)?.ref ?? null;
}

/** A drop target for references: marked while one is over it, `onRef` on the drop. */
export function dropProps(onRef: (ref: PendingRef) => void, mark: (over: boolean) => void = () => {}) {
  const over = (e: DragEvent) => {
    // One of ours that is no reference is still caught, so its words are never dropped in as text.
    if (!carriesOurs(e)) return;
    e.preventDefault();
    if (!carriesRef(e)) {
      if (e.dataTransfer) e.dataTransfer.dropEffect = "none";
      return;
    }
    // "copy", which every engine takes (WebKit turns a "link" away where the source allows "all").
    if (e.dataTransfer) e.dataTransfer.dropEffect = "copy";
    mark(true);
  };
  return {
    onDragEnter: over,
    onDragOver: over,
    onDragLeave: () => mark(false),
    onDrop: (e: DragEvent) => {
      mark(false);
      if (!carriesOurs(e)) return;
      e.preventDefault();
      const ref = readRef(e);
      delete document.documentElement.dataset.dragging;
      clearOwnDrag();
      if (ref) onRef(ref);
    },
  };
}

// A drag with no HTML drag and drop under it. iPadOS Safari (and the home-screen app) often never starts one from a
// sidebar row: a trackpad's quick click-and-drag, or a finger held then moved. The row then drags itself on its
// pointer: a chip follows the pointer, a target under it is marked, and the release hands it the reference. A browser
// that does start its own drag (`dragstart`) ends this one at once, so a desktop's drag and drop, the sidebar's order,
// its swipes and its scroll are as they were.

/** Where a reference dragged on the pointer may land: `accepts` it or not, marked `over`, given it on `drop`. */
export interface RefDropTarget {
  accepts?: (ref: PendingRef) => boolean;
  over: (on: boolean) => void;
  drop: (ref: PendingRef) => void;
}

const targets = new WeakMap<Element, RefDropTarget>();

/** Marks an element as a target for a reference dragged on the pointer (alongside its `dropProps`). */
export function refDropTarget(el: HTMLElement, t: RefDropTarget): void {
  targets.set(el, t);
  el.dataset.refDrop = "";
}

/**
 * The target under a point that takes this reference: the topmost element there and its targets, the innermost first.
 * Never one painted beneath something else (a toast, a popover, a panel over the composer).
 */
function targetAt(x: number, y: number, ref: PendingRef): RefDropTarget | null {
  const hit = document.elementFromPoint(x, y);
  for (let el = hit?.closest("[data-ref-drop]") ?? null; el; el = el.parentElement?.closest("[data-ref-drop]") ?? null) {
    const t = targets.get(el);
    if (t && (t.accepts?.(ref) ?? true)) return t;
  }
  return null;
}

/** How far a mouse, a pen or a trackpad goes before its press drags; how long a finger holds before it does. */
const MOVE_PX = 10;
const HOLD_MS = 350;
/** How far a finger may wander while it holds: past it, it scrolls or swipes. */
const HOLD_SLOP_PX = 8;
/**
 * How far a finger past its hold may wander and still be its context menu's (Wave N9c, `kit/ContextMenuHost.tsx`), both
 * before that menu opens (`LONG_PRESS.COMMIT_MS`) and once it is up: past it, the row drags and the menu goes, or never
 * comes (iOS's lift from a menu's preview). A still finger's jitter stays.
 */
const MENU_SLOP_PX = 3;
/** How near a list's edge (px) a row being put in order scrolls it, and how far a frame scrolls it at most. */
const EDGE_PX = 36;
const EDGE_STEP_PX = 14;
/** How far a drag that began in the edge band moves towards that edge before it scrolls the list (px). */
const EDGE_ARM_PX = 6;
/** A frame at 60Hz (ms): the edge's step is per this long, so a 120Hz screen scrolls no faster. */
const FRAME_MS = 1000 / 60;

/**
 * A row that is also put in order among its list's (the rail's projects, the discussions, the outcomes): while the
 * pointer is over the list, `move` shows where the row would land and says so (`true`), and no reference target is
 * marked; off the list it clears its mark (`false`), and the drag is a reference's again. Let go over the list, `drop`
 * puts it there (`true`: never also dropped as a reference). `cancel` clears every mark, however the drag ended (after
 * a drop too). `scroller`: the list that scrolls as the pointer nears its edge; `inset`: how much of its foot something
 * stands over (a phone's dock), where that edge is then, and past which the list goes on scrolling; null, nothing does.
 */
export interface PointerReorder {
  start?: () => void;
  move: (x: number, y: number) => boolean;
  drop: (x: number, y: number) => boolean;
  cancel: () => void;
  scroller?: () => HTMLElement | null;
  inset?: () => { bottom: number } | null;
}

let pointerDrag: { ref: PendingRef | null; ghost: HTMLElement | null; over: RefDropTarget | null; order: PointerReorder | null; ordering: boolean } | null = null;

/**
 * Sent on the window as a drag on the pointer starts (`detail.pointerId`): a held finger's context menu (Wave N9c) lets
 * the finger go to it, and closes.
 */
export const REF_DRAG_START = "pill:ref-drag-start";
/** The cancels a held finger's context menu sends as it opens (`menuTookHold`): a row lifted to drag outlives them. */
const menuCancels = new WeakSet<Event>();
/**
 * Marks the `pointercancel` a held finger's context menu sends as it opens. Whatever else waited on the finger (a row's
 * swipe) lets go; a row already lifted to drag stays lifted, so moved on, it drags (and the menu goes), and let go
 * where it is, it is the menu's: iOS's context menu and drag, on one hold.
 */
export function menuTookHold<E extends Event>(e: E): E {
  menuCancels.add(e);
  return e;
}

/**
 * A sweep of the list's ticks under way (`<html data-sweeping>`, the batch settle's hold or a tick dragged across rows):
 * the press is the sweep's, never a row's drag.
 */
const sweeping = (): boolean => typeof document !== "undefined" && document.documentElement.dataset.sweeping !== undefined;

/** When the last drag on the pointer ended (the events' own clock): a press before it and one after are no double press. */
let draggedUntil = -Infinity;
/** Whether a drag on the pointer is under way: a tap told at the window, heard before the drag's own release, is none. */
export const pointerDragging = (): boolean => pointerDrag !== null;
/** When the last drag on the pointer ended, on the events' clock (`performance.now()`, `Event.timeStamp`). */
export const pointerDragEndedAt = (): number => draggedUntil;

/**
 * Pre-registered on a row as it is drawn: a touch on it starts cancelable (non-passive `touchstart`), so once its hold
 * has lifted the row its moves are refused as a pan and the list never scrolls under the finger. WebKit and Chrome
 * settle whether a touch can be refused as it starts: a `touchmove` listener added only once the hold is up is too
 * late. A finger that moves before its hold is up still scrolls (nothing is refused then).
 */
let holdingTouch: HTMLElement | null = null;
function refusePan(this: HTMLElement, t: TouchEvent): void {
  if (holdingTouch === this && t.cancelable) t.preventDefault();
}
function blockingStart(): void {}
const noPanRows = new WeakSet<HTMLElement>();
function keepNoPan(el: HTMLElement): void {
  if (noPanRows.has(el)) return;
  noPanRows.add(el);
  el.addEventListener("touchstart", blockingStart, { passive: false });
  el.addEventListener("touchmove", refusePan, { passive: false });
}

function ghostOf(ref: PendingRef): HTMLElement {
  const g = document.createElement("div");
  g.className = "ref-ghost";
  g.setAttribute("aria-hidden", "true");
  g.dataset.kind = ref.kind;
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("class", "ic");
  const mark = refSymbol(ref.kind, ref.id);
  const turn = turns(mark);
  if (turn !== undefined) svg.setAttribute("data-turns", turn);
  const use = document.createElementNS("http://www.w3.org/2000/svg", "use");
  use.setAttribute("href", `#${mark}`);
  svg.append(use);
  const name = document.createElement("span");
  name.textContent = ref.title || ref.id;
  // A View's own icon, as its row wears it.
  g.append(ownIconNode(refOwn(ref.kind, ref.id)) ?? svg, name);
  return g;
}

/**
 * What the browser draws under a mouse's own drag: the chip a finger drags, by the pointer (`CHIP_AT`), never a copy of
 * the row it was lifted from. With no reference (a row only put in order) nothing at all: its line says where it lands.
 * Set as the drag starts; the element the picture is taken of is off the page and gone a frame later.
 */
export function setDragChip(e: DragEvent, ref: PendingRef | null): void {
  if (!e.dataTransfer?.setDragImage) return;
  const at = document.createElement("div");
  at.className = "ref-drag-at";
  at.setAttribute("aria-hidden", "true");
  if (ref) {
    // Held off the pointer by clear room round it (not every browser takes an offset outside the picture), and room for its
    // shadow on the far sides.
    at.style.padding = `${CHIP_AT.y}px 24px 36px ${CHIP_AT.x}px`;
    at.append(ghostOf(ref));
  }
  document.body.append(at);
  e.dataTransfer.setDragImage(at, 0, 0);
  requestAnimationFrame(() => at.remove());
}

/** Where a dragged chip stands off the pointer: right of it and below. */
const CHIP_AT = { x: 12, y: 14 };
/** The least room between a chip and the window's edges. */
const CHIP_EDGE = 8;

/** Where the chip a pointer drags stands: beside it, and whole in the window, so a long name is never cut at its edge. */
export function chipAt(at: { x: number; y: number }, chip: { w: number; h: number }, win: { w: number; h: number }): { x: number; y: number } {
  const within = (v: number, most: number) => Math.max(CHIP_EDGE, Math.min(v, most - CHIP_EDGE));
  return { x: within(at.x + CHIP_AT.x, win.w - chip.w), y: within(at.y + CHIP_AT.y, win.h - chip.h) };
}

/**
 * A sidebar row (`el`) that drags its reference on the pointer when the browser starts no drag of its own. `off`: a
 * press that is not the row's to drag (on one of its actions, while it is renamed, mid-sweep). `reorder`: the row's
 * place among its list's, read as the drag starts (none: a reference only). A row with an order and no reference (a View
 * on a hub that takes none) is only put in order: no chip follows the pointer, and nothing off the list is marked.
 * `grip`: a press on the row's own handle, where a finger drags at once, with no hold: the page never pans from there. One
 * let go where it was is a tap still, the handle's click.
 */
export function pointerRefDrag(el: HTMLElement, opts: { ref: () => PendingRef | null; off?: (e: PointerEvent) => boolean; reorder?: () => PointerReorder | null | undefined; grip?: (e: PointerEvent) => boolean }): void {
  keepNoPan(el);
  el.addEventListener("pointerdown", (down) => {
    if (!down.isPrimary || down.button !== 0 || down.altKey || down.ctrlKey || down.metaKey || down.shiftKey || pointerDrag || opts.off?.(down)) return;
    const touch = down.pointerType === "touch";
    const id = down.pointerId;
    const x0 = down.clientX;
    const y0 = down.clientY;
    const gripped = touch && !!opts.grip?.(down);
    let held = !touch || gripped;
    let hold = 0;
    let engaged = false;
    let lastX = x0;
    let lastY = y0;
    // Where the finger was before any drag (its last move), and where it stood as its hold was up, then again as its
    // context menu took the press (`menuTookHold`): from there, a move past `MENU_SLOP_PX` drags.
    let nowX = x0;
    let nowY = y0;
    let restAt: { x: number; y: number } | null = gripped ? { x: x0, y: y0 } : null;
    let scrolling = 0;
    // The chip's size, read once as it is drawn: its words do not change under a drag.
    let chip = { w: 0, h: 0 };
    // The edge's scroll, armed once the pointer has left the edge band after the lift or gone `EDGE_ARM_PX` towards
    // that edge: a row lifted where it sits by the list's foot (a phone's thumb) and let go there never scrolls the
    // list under it (and so is never put somewhere else). `edgeAt`: where the drag was as it engaged; `edgeTs`: the
    // last scrolled frame's time.
    let edgeArmed = false;
    let edgeAt = { x: x0, y: y0 };
    let edgeTs = 0;
    // The release of a drag is the row's own (its swipe settles on it) and goes no further: a listener above the row
    // never takes it for a tap. Heard after the row's own listeners, on the row the pointer is captured to.
    const ownUp = (e: PointerEvent) => {
      if (e.pointerId === id) e.stopPropagation();
    };
    const place = (x: number, y: number) => {
      const d = pointerDrag;
      if (!d) return;
      lastX = x;
      lastY = y;
      // Over its own list the row is put in order: the reference's targets are let go, the chip steps aside (CSS).
      const ordering = d.order?.move(x, y) ?? false;
      if (ordering !== d.ordering) {
        d.ordering = ordering;
        if (ordering && d.ghost) d.ghost.dataset.mode = "reorder";
        else delete d.ghost?.dataset.mode;
      }
      if (d.ghost) {
        const to = chipAt({ x, y }, chip, { w: window.innerWidth, h: window.innerHeight });
        d.ghost.style.transform = `translate3d(${Math.round(to.x)}px, ${Math.round(to.y)}px, 0)`;
      }
      const t = ordering || !d.ref ? null : targetAt(x, y, d.ref);
      if (t !== d.over) {
        d.over?.over(false);
        d.over = t;
        t?.over(true);
      }
      if (d.order?.scroller && !scrolling) scrolling = requestAnimationFrame(edgeScroll);
    };
    // Near the list's edge (or just past it), the list scrolls under a row being put in order, faster the nearer.
    const edgeScroll = (ts: number) => {
      scrolling = 0;
      const d = pointerDrag;
      const s = d?.order?.scroller?.();
      if (!d || !s) return void (edgeTs = 0);
      const box = s.getBoundingClientRect();
      const inset = d.order?.inset?.() ?? null;
      const across = s.scrollWidth > s.clientWidth + 1 && s.scrollHeight <= s.clientHeight + 1;
      const [at, lo, hi, side0, side1] = across ? [lastX, box.left, box.right, box.top, box.bottom] : [lastY, box.top, box.bottom - (inset?.bottom ?? 0), box.left, box.right];
      const side = across ? lastY : lastX;
      if (side < side0 || side > side1 || at < lo - 24 || (!inset && at > hi + 24)) return void (edgeTs = 0);
      const depth = at < lo + EDGE_PX ? -Math.min(EDGE_PX, lo + EDGE_PX - at) : at > hi - EDGE_PX ? Math.min(EDGE_PX, at - (hi - EDGE_PX)) : 0;
      if (!edgeArmed) {
        const from = across ? edgeAt.x : edgeAt.y;
        // Out of the band once, or well on towards its edge: from then on the edge scrolls.
        if (!depth || (depth < 0 ? from - at : at - from) >= EDGE_ARM_PX) edgeArmed = true;
      }
      if (!depth || !edgeArmed) return void (edgeTs = 0);
      // Per 60Hz frame, by the time that passed (a frame missed is made up, a long stall is not).
      const frames = edgeTs ? Math.min(Math.max(ts - edgeTs, 0), 50) / FRAME_MS : 1;
      edgeTs = ts;
      const step = (EDGE_STEP_PX * Math.abs(depth) * frames) / EDGE_PX;
      const by = Math.sign(depth) * Math.max(1, Math.round(step));
      const before = across ? s.scrollLeft : s.scrollTop;
      if (across) s.scrollLeft += by;
      else s.scrollTop += by;
      if ((across ? s.scrollLeft : s.scrollTop) === before) return void (edgeTs = 0);
      // The rows moved under a pointer that stayed: where it would land is read again.
      place(lastX, lastY);
      if (!scrolling) scrolling = requestAnimationFrame(edgeScroll);
    };
    const engage = (x: number, y: number) => {
      const ref = opts.ref();
      const order = opts.reorder?.() ?? null;
      if ((!ref && !order) || sweeping()) return void stop();
      engaged = true;
      // Its moves and its release kept in this document, also over a preview's frame of its own.
      try {
        el.setPointerCapture?.(id);
      } catch {
        // A pointer the browser no longer knows: the window's listeners still hear it.
      }
      const ghost = ref ? ghostOf(ref) : null;
      if (ref) rememberTitle(ref.id, ref.title);
      if (ghost) {
        document.body.append(ghost);
        chip = { w: ghost.offsetWidth, h: ghost.offsetHeight };
      }
      edgeArmed = false;
      edgeAt = { x, y };
      edgeTs = 0;
      pointerDrag = { ref, ghost, over: null, order, ordering: false };
      document.documentElement.dataset.dragging = "ref";
      // A held finger's menu open on this press closes (before the drag's first target is read under the finger).
      window.dispatchEvent(new CustomEvent(REF_DRAG_START, { detail: { pointerId: id } }));
      getSelection()?.removeAllRanges();
      el.addEventListener("pointerup", ownUp);
      order?.start?.();
      place(x, y);
    };
    const move = (e: PointerEvent) => {
      if (e.pointerId !== id) return;
      if (engaged) {
        // Its own now: the row's swipe and the page's other pointer work never see it.
        e.stopImmediatePropagation();
        e.preventDefault();
        // A mouse whose release was lost (outside the window, to a menu): nothing drags.
        if (e.pointerType !== "touch" && e.buttons === 0) return void stop(e.timeStamp);
        return place(e.clientX, e.clientY);
      }
      const dx = e.clientX - x0;
      const dy = e.clientY - y0;
      nowX = e.clientX;
      nowY = e.clientY;
      if (!held) {
        // A finger that moves before its hold is a scroll or a swipe.
        if (Math.hypot(dx, dy) > HOLD_SLOP_PX) stop();
        return;
      }
      if (touch) {
        // Held, its context menu up or about to be: a still finger's jitter is the menu's, a move on is the drag's.
        if (restAt && Math.hypot(e.clientX - restAt.x, e.clientY - restAt.y) <= MENU_SLOP_PX) return;
        engage(e.clientX, e.clientY);
        // The move that lifts the row is the drag's too: the row's swipe never measures it (else its tray peeks out
        // for the whole drag). The page's tap listener, heard before this one, still sees it.
        if (engaged) {
          e.stopImmediatePropagation();
          e.preventDefault();
        }
        return;
      }
      if (e.buttons === 0) return void stop();
      if (Math.hypot(dx, dy) < MOVE_PX) return;
      // Out of the row, well across towards the pane, or along its list (a tall row put in order): within it, a short
      // wobble is still a press.
      const box = el.getBoundingClientRect();
      const out = e.clientX < box.left || e.clientX > box.right || e.clientY < box.top || e.clientY > box.bottom;
      if (out || Math.abs(dx) > 24 || Math.abs(dy) > 14) engage(e.clientX, e.clientY);
    };
    // While a finger drags, the page does not scroll under it.
    const touchMove = (e: TouchEvent) => {
      if (engaged && e.cancelable) e.preventDefault();
    };
    const up = (e: PointerEvent) => {
      if (e.pointerId !== id) return;
      const d = pointerDrag;
      if (engaged && d) {
        swallowClick(touch);
        // Let go over its own list: put in order there, never also a reference.
        const ordered = d.order?.drop(e.clientX, e.clientY) ?? false;
        const t = ordered || !d.ref ? null : targetAt(e.clientX, e.clientY, d.ref);
        stop(e.timeStamp);
        if (d.ref) t?.drop(d.ref);
        return;
      }
      stop();
    };
    const cancel = (e: Event) => {
      if (e instanceof PointerEvent && e.pointerId !== id) return;
      // A held finger's context menu took the press: the row stays lifted, waiting for a move on (`menuTookHold`).
      if (touch && held && !engaged && menuCancels.has(e)) return void (restAt = { x: nowX, y: nowY });
      stop(e.timeStamp);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || !engaged) return;
      e.preventDefault();
      e.stopPropagation();
      stopThenNoClick();
      stop(e.timeStamp);
    };
    // Let go with Escape while still pressed: the release that follows is no click either (a finger's short drag is a
    // tap to the browser), on the row it began on or on what it ends over.
    function stopThenNoClick() {
      const end = (u: PointerEvent) => {
        if (u.pointerId !== id) return;
        window.removeEventListener("pointerup", end, true);
        window.removeEventListener("pointercancel", end, true);
        if (u.type === "pointerup") swallowClick(touch);
      };
      window.addEventListener("pointerup", end, true);
      window.addEventListener("pointercancel", end, true);
    }
    // Lifted, or a finger held past its hold: the press is the drag's, and the OS's long-press menu (which would take
    // the pointer away) never opens over it. A row's own menu is never a long press (its More, its swipe).
    const blockContext = (e: Event) => {
      if (engaged || (touch && held)) e.preventDefault();
    };
    function stop(at?: number) {
      clearTimeout(hold);
      if (holdingTouch === el) holdingTouch = null;
      cancelAnimationFrame(scrolling);
      scrolling = 0;
      window.removeEventListener("pointermove", move, true);
      window.removeEventListener("pointerup", up, true);
      window.removeEventListener("pointercancel", cancel, true);
      window.removeEventListener("dragstart", cancel, true);
      window.removeEventListener("keydown", key, true);
      window.removeEventListener("blur", cancel);
      window.removeEventListener("touchmove", touchMove);
      window.removeEventListener("contextmenu", blockContext, true);
      const d = pointerDrag;
      if (!engaged || !d) return;
      engaged = false;
      // On the events' own clock (`Event.timeStamp`), as the presses it is told against are: never when a busy page got
      // to this one.
      draggedUntil = at ?? performance.now();
      // Kept for the release under way (its row's listeners come after this one), then gone.
      setTimeout(() => el.removeEventListener("pointerup", ownUp), 0);
      try {
        if (el.hasPointerCapture?.(id)) el.releasePointerCapture(id);
      } catch {
        // Gone with the pointer already.
      }
      pointerDrag = null;
      d.over?.over(false);
      d.order?.cancel();
      d.ghost?.remove();
      delete document.documentElement.dataset.dragging;
    }
    // On the handle it is the row's from the start.
    if (gripped) holdingTouch = el;
    // A finger held still lifts the row: from then on its moves drag it, never the list under it.
    if (touch && !gripped)
      hold = window.setTimeout(() => {
        // A sweep that began on the same hold (sooner) has the finger: this row stands down.
        if (sweeping()) return void stop();
        held = true;
        restAt = { x: nowX, y: nowY };
        holdingTouch = el;
      }, HOLD_MS);
    window.addEventListener("pointermove", move, true);
    window.addEventListener("pointerup", up, true);
    window.addEventListener("pointercancel", cancel, true);
    // The browser's own drag started after all: it is the drag, this one is let go.
    window.addEventListener("dragstart", cancel, true);
    window.addEventListener("keydown", key, true);
    window.addEventListener("blur", cancel);
    window.addEventListener("touchmove", touchMove, { passive: false });
    window.addEventListener("contextmenu", blockContext, true);
  });
}

/**
 * The click a pointer drag ends in is not a click on what it ended over. A mouse's comes in the same task as its
 * release, or never; a finger's is the browser's tap, a task or more later (as a swipe's is, `swipe.ts`): it is
 * waited for a little longer.
 */
function swallowClick(touch = false): void {
  const eat = (e: MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
  };
  window.addEventListener("click", eat, { capture: true, once: true });
  setTimeout(() => window.removeEventListener("click", eat, true), touch ? 400 : 0);
}
