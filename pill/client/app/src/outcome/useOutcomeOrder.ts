// A project's outcomes put in order by hand on its Overview: dragged by a mouse, or by a finger from the row's handle, moved
// by the keys on the handle, or from its Move menu. Inside the area handed in (what scrolls between the page's bar and its
// composer) a drag puts them in order; anywhere else the same drag is a reference, as the sidebar's is: over the composer
// the rows go back, and let go there the outcome is attached. The order is their priority (`outcome.reorder`).
//
// The list is drawn in the new order as it is made: the row held stands where it would land and the others slide to make
// room. Where it lands is read from how the rows are laid out, never from one still sliding (`order.ts` `landingAt`).

import { createEffect, createMemo, createSignal, flush, onCleanup } from "solid-js";
import type { Accessor } from "solid-js";
import type { Row } from "@pill/sync";
import { clearOwnDrag, onAction, pointerRefDrag, putRef, readRef, setDragChip } from "../attach/drag";
import type { PointerReorder } from "../attach/drag";
import type { PendingRef } from "../attach/format";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/shell";
import { hapticDetent, hapticImpact } from "../platform/haptics";
import { phone } from "../route";
import { announce } from "../shell/Announcer";
import { sendSaid } from "../shell/sendSaid";
import { msOf, reducedMotion } from "../shell/spatialTransition";
import { str } from "../ui";
import { inOrder, landingAt, moveId, moveOfKey, movedTo } from "./order";
import type { Move } from "./order";

/** How long an order the hub took is shown while the rows have yet to say it (another device may move it on). */
const HELD_MS = 5_000;
/** How long the handle moved by a key is kept in focus through what the list still does. */
const FOCUS_MS = 3_000;

/** What glides a row to where it stands now, by row: one at a time. */
const gliding = new WeakMap<Element, Animation>();

/**
 * Runs `change` (the rows drawn in another order) and slides each row from where it was seen to where it stands then.
 * `held`: the row under the pointer, which stands in its place at once. Only what is near the window moves, and nothing
 * where less motion is asked for.
 */
function glide(list: HTMLElement | undefined, held: string | null, change: () => void): void {
  const rows = list ? [...list.children] : [];
  const was = rows.map((li) => li.getBoundingClientRect().top);
  for (const li of rows) {
    gliding.get(li)?.cancel();
    gliding.delete(li);
  }
  change();
  flush();
  if (reducedMotion()) return;
  const said = getComputedStyle(document.documentElement);
  const how = { duration: msOf(said.getPropertyValue("--u-move"), 220), easing: said.getPropertyValue("--u-ease").trim() || "ease-out" };
  const near = (y: number) => y > -200 && y < window.innerHeight + 200;
  rows.forEach((li, i) => {
    const top = li.getBoundingClientRect().top;
    const by = was[i]! - top;
    if (!li.isConnected || Math.abs(by) < 0.5 || !near(top) || !near(was[i]!) || (li as HTMLElement).dataset.rowId === held) return;
    const a = li.animate([{ transform: `translateY(${by}px)` }, { transform: "none" }], how);
    gliding.set(li, a);
    a.onfinish = () => void (gliding.get(li) === a && gliding.delete(li));
  });
}

/** What a ranked row's `li` takes. */
export interface OrderRow {
  ref: (li: HTMLElement) => void;
  onDragStart: (e: DragEvent) => void;
  onDragEnd: () => void;
}

export interface OutcomeOrder {
  /** The ranked rows as they are drawn: in the order being made, else the one just asked for, else as the rows say. */
  rows: Accessor<Row[]>;
  /** The same without the order a row held would make: the ranks as they stand. */
  standing: Accessor<Row[]>;
  /** Whether there is an order to change: two or more. */
  on: () => boolean;
  /** The row held now. */
  lifted: Accessor<string | null>;
  /** The list. */
  list: (el: HTMLElement) => void;
  row: (ref: () => PendingRef) => OrderRow;
  /** A key on a row's handle. */
  key: (e: KeyboardEvent, id: string) => void;
  move: (id: string, move: Move) => void;
  /** Whether a move would do anything, for the row as it stands. */
  can: (id: string, move: Move) => boolean;
  /** The row's handle, for what opens from it. */
  handle: (id: string) => HTMLElement | null;
}

/** Where a drag puts the rows in order. */
export interface OrderFrame {
  area: () => HTMLElement | null;
  /** What scrolls the list as a drag nears its edge. */
  scroller: () => HTMLElement | null;
  /**
   * On a phone, how much of its foot the dock stands over: a finger there is at the list's foot still, as a phone has
   * nowhere else to let a row go. Null off a phone.
   */
  inset: () => { bottom: number } | null;
}

/** Never a drag from something of the row's own (Copy ID): its name and its handle are the row. */
export const notTheRow = (e: Event): boolean => onAction(e.target) && !(e.target as Element).closest(".led-go, .led-grip");

export function useOutcomeOrder(project: () => string, saved: Accessor<Row[]>, frame: OrderFrame): OutcomeOrder {
  const [lifted, setLifted] = createSignal<string | null>(null, { ownedWrite: true });
  /** The order the row held would make if it were let go now. */
  const [preview, setPreview] = createSignal<readonly string[] | null>(null, { ownedWrite: true });
  /** The order just asked for, until the rows say it, the hub refuses it, or its time is up. */
  const [held, setHeld] = createSignal<readonly string[] | null>(null, { ownedWrite: true });
  const idOf = (o: Row) => str(o.id);
  const settled = createMemo(() => inOrder(saved(), held(), idOf));
  const rows = createMemo(() => inOrder(settled(), preview(), idOf));
  const ids = () => settled().map(idOf);
  let list: HTMLElement | undefined;

  createEffect(
    () => {
      const h = held();
      const now = saved().map(idOf);
      return !!h && h.filter((id) => now.includes(id)).join() === now.filter((id) => h.includes(id)).join();
    },
    (said) => void (said && setHeld(null)),
  );

  const handle = (id: string) => list?.querySelector<HTMLElement>(`.led-grip[data-id="${CSS.escape(id)}"]`) ?? null;
  // A row moved in the page drops the focus its handle had: found again after each move, and for a moment after, while
  // the hub's answer may move it once more. Focus the member has put elsewhere since, in the list or out of it, is left there.
  let refocus: { id: string; until: number } | null = null;
  const focusHandle = () => {
    if (!refocus || performance.now() > refocus.until) return void (refocus = null);
    const at = document.activeElement;
    const el = handle(refocus.id);
    if (at && at !== document.body && at !== el) return void (refocus = null);
    if (!el || el === at) return;
    el.focus({ preventScroll: true });
    el.closest("li")?.scrollIntoView({ block: "nearest" });
  };
  createEffect(
    () => rows().map(idOf).join(),
    () => void (refocus && requestAnimationFrame(focusHandle)),
  );

  let asked = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  // An answer that comes once the page is gone has nothing to put back, and starts no clock.
  onCleanup(() => {
    asked++;
    clearTimeout(timer);
  });
  /** Draws `order`, sends it and says where `id` went. */
  const put = (order: readonly string[], id: string) => {
    setPreview(null);
    setLifted(null);
    if (order.join() === ids().join()) return;
    const name = str(saved().find((o) => o.id === id)?.title);
    const mine = ++asked;
    clearTimeout(timer);
    setHeld(order);
    const back = () => void (mine === asked && glide(list, null, () => setHeld(null)));
    sendSaid("outcome.reorder", { project: project(), order: [...order] }, t("shell.side.notReordered")).answer.then((a) => {
      if (!a.ok) back();
      else if (mine === asked) timer = setTimeout(back, HELD_MS);
    }, back);
    announce(t("shell.side.moved", { name, n: String(order.indexOf(id) + 1), of: String(order.length) }));
  };

  /** Where `id` would land for a pointer at `y` in the window; the list is drawn so. */
  const over = (id: string, y: number) => {
    if (!list) return;
    const laid = [...list.querySelectorAll<HTMLElement>(":scope > li[data-ranked]")].map((li) => ({ id: li.dataset.rowId!, top: li.offsetTop, height: li.offsetHeight }));
    // Under what stands over the foot of the page nothing is seen: a pointer there is at its edge.
    const foot = (frame.scroller()?.getBoundingClientRect().bottom ?? Infinity) - (frame.inset()?.bottom ?? 0);
    show(id, landingAt(laid, id, Math.min(y, foot) - list.getBoundingClientRect().top));
  };
  const show = (id: string, order: readonly string[] | null) => {
    const was = rows().map(idOf).join();
    if ((order ?? ids()).join() === was) return void setPreview(order);
    glide(list, order && id, () => setPreview(order));
    if (order) hapticDetent();
  };
  const inArea = (x: number, y: number): boolean => {
    const b = frame.area()?.getBoundingClientRect();
    return !!b && x >= b.left && x <= b.right && y >= b.top && (y <= b.bottom || !!frame.inset());
  };
  const drop = (id: string) => put(preview() ?? ids(), id);
  const letGo = (id: string) => {
    show(id, null);
    setLifted(null);
  };

  // A drag of the browser's, heard on the window while it lasts: over the area it is ours, and nothing under it takes it for
  // a reference; anywhere else the rows go back, and it is whatever it is over's.
  const ours = (e: DragEvent): string | null => {
    const id = lifted();
    const r = id ? readRef(e) : null;
    return r?.kind === "outcome" && r.id === id && saved().length > 1 ? id : null;
  };
  const dragOver = (e: DragEvent) => {
    const id = lifted();
    if (!id) return;
    if (!frame.area()?.contains(e.target as Node)) return show(id, null);
    if (!ours(e)) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
    over(id, e.clientY);
  };
  // Another row is entered before anything is over it, which waits for the pointer's next move. Let go in between, the drop is
  // here alone: not taken, it is refused, and the row's place not worked out, it lands where the pointer was before.
  const dragEnter = (e: DragEvent) => {
    const id = frame.area()?.contains(e.target as Node) ? ours(e) : null;
    if (!id) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
    over(id, e.clientY);
  };
  const dropped = (e: DragEvent) => {
    if (!frame.area()?.contains(e.target as Node)) return;
    const id = ours(e);
    if (!id) return;
    e.preventDefault();
    e.stopPropagation();
    over(id, e.clientY);
    drop(id);
  };
  /** The browser's own drag is under way, heard on the window. */
  let hearing = false;
  const hear = () => {
    hearing = true;
    window.addEventListener("dragenter", dragEnter, true);
    window.addEventListener("dragover", dragOver, true);
    window.addEventListener("drop", dropped, true);
  };
  const stopHearing = () => {
    hearing = false;
    window.removeEventListener("dragenter", dragEnter, true);
    window.removeEventListener("dragover", dragOver, true);
    window.removeEventListener("drop", dropped, true);
  };
  const endDrag = () => {
    stopHearing();
    delete document.documentElement.dataset.dragging;
    clearOwnDrag();
  };
  // Left with a row held, its `dragend` may never be heard here: the page says a drag is on no longer.
  onCleanup(() => (hearing ? endDrag() : stopHearing()));
  // The outcome held was closed, or put off, by someone else: its row is gone, and with it the `dragend` that would end this.
  createEffect(
    () => {
      const id = lifted();
      return id !== null && !saved().some((o) => idOf(o) === id);
    },
    (gone) => {
      if (!gone) return;
      setPreview(null);
      setLifted(null);
      if (hearing) endDrag();
    },
  );

  const pointerOrder = (id: string): PointerReorder | null => {
    if (saved().length < 2) return null;
    const move = (x: number, y: number): boolean => {
      if (lifted() !== id) return false;
      if (!inArea(x, y)) return show(id, null), false;
      over(id, y);
      return true;
    };
    return {
      start: () => {
        setLifted(id);
        hapticImpact("light");
      },
      move,
      drop: (x, y) => {
        if (!move(x, y)) return false;
        drop(id);
        return true;
      },
      // After a drop too, when nothing is held any more.
      cancel: () => void (lifted() === id && letGo(id)),
      scroller: frame.scroller,
      inset: frame.inset,
    };
  };

  const can = (id: string, move: Move) => movedTo(move, ids().indexOf(id), ids().length) !== null;
  const move = (id: string, by: Move) => {
    const now = ids();
    const to = movedTo(by, now.indexOf(id), now.length);
    refocus = { id, until: performance.now() + FOCUS_MS };
    if (to !== null) glide(list, null, () => put(moveId(now, id, to), id));
    focusHandle();
  };

  return {
    rows,
    standing: settled,
    on: () => saved().length > 1,
    lifted,
    list: (el) => (list = el),
    row: (ref) => {
      let off = false;
      return {
        ref: (li) => {
          li.addEventListener("pointerdown", (e) => void (off = notTheRow(e)), true);
          pointerRefDrag(li, {
            // A phone has nowhere to drop a reference: there the drag is for the order alone.
            ref: () => (phone() ? null : ref()),
            off: notTheRow,
            grip: (e) => !!(e.target as Element).closest(".led-grip"),
            reorder: () => pointerOrder(ref().id),
          });
        },
        onDragStart: (e) => {
          if (off) return e.preventDefault();
          const r = ref();
          putRef(e, r);
          setDragChip(e, r);
          if (e.dataTransfer) e.dataTransfer.effectAllowed = "all";
          document.documentElement.dataset.dragging = "ref";
          setLifted(r.id);
          hear();
        },
        onDragEnd: () => {
          endDrag();
          const id = lifted();
          if (id) letGo(id);
        },
      };
    },
    key: (e, id) => {
      const by = moveOfKey(e);
      if (!by || lifted()) return;
      e.preventDefault();
      move(id, by);
    },
    move,
    can,
    handle,
  };
}
