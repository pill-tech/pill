// Cloud sandbox providers put in order by hand (settings/Sandboxes.tsx): a grip at the start of each row, dragged by a
// mouse, a pen or a finger, or moved by the arrow keys. The grip alone takes the touch, so the page still scrolls under
// a finger anywhere else on the row, and a press on the row still opens its page. The others step aside for the row held,
// so the gap is where it lands and every rank stays in sight. What it does is sandboxOrder.ts's.

import { Show, createEffect, createMemo, createSignal, flush, onCleanup } from "solid-js";
import type { JSX } from "@solidjs/web";
import type { Row } from "@pill/sync";
import { Ic, str } from "../ui";
import { hapticDetent } from "../platform/haptics";
import { announce } from "../shell/Announcer";
import { msOf, reducedMotion } from "../shell/spatialTransition";
import { toast } from "../kit/Toast";
import type { Wrote } from "./Form";
import { asideBy, inOrder, keyStep, moveId, slotOver } from "./sandboxOrder";

/** The order just asked for, shown at once on every page of the area until the workspace says it (or refuses). */
const [held, setHeld] = createSignal<string[] | null>(null, { ownedWrite: true });
let asked = 0;
/** How long an order the hub took is shown while the workspace row has yet to say it (another device may move it on). */
const HELD_MS = 5_000;

/** `saved` in the order held, and let go of as soon as the workspace says that order. */
export function useHeldOrder(saved: () => Row[]): () => Row[] {
  createEffect(
    () => [held(), saved().map((p) => str(p.id)).join()] as const,
    ([h, now]) => void (h && h.join() === now && setHeld(null)),
  );
  return createMemo(() => inOrder(saved(), held()));
}

/** Shows `ids` as the order and sends it (`write`): refused, the order is as saved again. The last asked for wins. */
export async function holdOrder(ids: string[], write: () => Promise<Wrote>): Promise<Wrote> {
  const mine = ++asked;
  setHeld(ids);
  const w = await write();
  if (mine !== asked) return w;
  if (w !== true) setHeld(null);
  else setTimeout(() => void (mine === asked && setHeld(null)), HELD_MS);
  return w;
}

export interface RowOrder {
  /** Whether there is an order to change. */
  on: () => boolean;
  /** Where a row stands, or would if what is held were let go now. */
  at: (id: string, i: number) => number;
  /** A row is held now. */
  lifted: () => boolean;
  /** The row's class: with a grip, and while it is held. */
  cls: (id: string) => string | undefined;
  /** The list's class: with grips, and while a row is held. */
  list: () => string | undefined;
  /**
   * The row's grip; draws nothing with one row. Made once, as the row is (never in a prop that reads the row): made
   * again at each write to the workspace, it would lose the keyboard's focus, or the finger that holds it.
   */
  grip: (id: string, name: () => string) => JSX.Element;
}

/** The list's rows that are put in order, as they stand in the page. */
const rowsIn = (list: HTMLElement): HTMLElement[] => [...list.querySelectorAll<HTMLElement>(":scope > li[data-provider]")];

/** What glides a row to where it stands now, by row: one at a time. */
const gliding = new WeakMap<HTMLElement, Animation>();
/** Every row where it stands, whatever glided or stepped aside cut short. */
function still(rows: HTMLElement[]): void {
  for (const li of rows) {
    gliding.get(li)?.cancel();
    gliding.delete(li);
    delete li.dataset.settling;
    li.style.transform = "";
  }
}

/**
 * Runs `change` (rows let go, put in another order) and glides each row from where it was drawn to where it stands
 * then, over 220ms (`--u-move`): a drop, Escape and the arrow keys alike. `moved` keeps its lifted look until it lies
 * still, so its words never cross a neighbour's. At once where less motion is asked for.
 */
function glide(list: HTMLElement, moved: HTMLElement, change: () => void): void {
  const was = rowsIn(list).map((li) => [li, li.getBoundingClientRect().top] as const);
  still(was.map(([li]) => li));
  change();
  flush();
  if (reducedMotion() || typeof moved.animate !== "function") return;
  const said = getComputedStyle(document.documentElement);
  const how = { duration: msOf(said.getPropertyValue("--u-move"), 220), easing: said.getPropertyValue("--u-ease").trim() || "ease-out" };
  for (const [li, top] of was) {
    const by = top - li.getBoundingClientRect().top;
    if (!li.isConnected || Math.abs(by) < 0.5) continue;
    const a = li.animate([{ transform: `translateY(${by}px)` }, { transform: "none" }], how);
    gliding.set(li, a);
    if (li === moved) li.dataset.settling = "";
    a.onfinish = () => {
      if (gliding.get(li) !== a) return;
      gliding.delete(li);
      delete li.dataset.settling;
    };
  }
}

/**
 * The rows of one list put in order by their grips. `ids`: as shown; `put`: sends an order; `rank`: a place in words,
 * said to a screen reader as a row takes it. Each row's `li` carries `data-provider`.
 */
export function useRowOrder(ids: () => string[], put: (ids: string[]) => Promise<Wrote>, rank: (at: number) => string): RowOrder {
  const [lift, setLift] = createSignal<{ id: string; to: number } | null>(null, { ownedWrite: true });
  // Lets go of the row held at once, nothing moved: the list it was measured in is no more.
  let letGo: (() => void) | undefined;
  onCleanup(() => letGo?.());
  createEffect(
    () => ids().join("\u0001"),
    () => letGo?.(),
  );
  const move = (id: string, name: string, to: number) => {
    const next = moveId(ids(), id, to);
    if (next.join() === ids().join()) return;
    announce(`${name}, ${rank(next.indexOf(id))}`);
    void put(next).then((w) => {
      if (w !== true) toast({ text: typeof w === "string" && w ? w : "Not moved", tone: "fault" });
    });
  };
  const down = (e: PointerEvent, id: string, name: string) => {
    if (e.button !== 0 || lift() || letGo) return;
    const grip = e.currentTarget as HTMLElement;
    const li = grip.closest<HTMLElement>("li[data-provider]");
    const list = li?.parentElement;
    if (!li || !list) return;
    e.preventDefault();
    grip.focus({ preventScroll: true });
    grip.setPointerCapture?.(e.pointerId);
    // Where each row stands, once, before any moves: from here on they are on their way.
    const rows = rowsIn(list);
    still(rows);
    const from = rows.indexOf(li);
    const base = list.getBoundingClientRect().top;
    const rest = rows.map((x) => {
      const r = x.getBoundingClientRect();
      return { top: r.top - base, h: r.height };
    });
    const mine = rest[from]!;
    const last = rest[rest.length - 1]!;
    // Where in the row the pointer took hold: the row stays under it, the page scrolled or not.
    const held = e.clientY - base - mine.top;
    let y = e.clientY;
    let to = from;
    setLift({ id, to });
    const follow = () => {
      // It stays within the list.
      const top = Math.max(rest[0]!.top, Math.min(last.top + last.h - mine.h, y - held - list.getBoundingClientRect().top));
      const dy = top - mine.top;
      li.style.transform = `translateY(${dy}px)`;
      const over = slotOver(rest, from, dy);
      if (over === to) return;
      to = over;
      setLift({ id, to });
      hapticDetent();
      rows.forEach((x, i) => {
        if (x === li) return;
        const by = asideBy(i, from, to, mine.h);
        x.style.transform = by ? `translateY(${by}px)` : "";
      });
    };
    const drag = (ev: PointerEvent) => {
      if (ev.pointerId !== e.pointerId) return;
      y = ev.clientY;
      follow();
    };
    const release = () => {
      letGo = undefined;
      window.removeEventListener("pointermove", drag);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", cancel);
      window.removeEventListener("keydown", escape, true);
      window.removeEventListener("scroll", follow, true);
    };
    const stop = (keep: boolean) => {
      release();
      glide(list, li, () => {
        setLift(null);
        if (keep) move(id, name, to);
      });
    };
    const up = (ev: PointerEvent) => void (ev.pointerId === e.pointerId && stop(true));
    const cancel = (ev: PointerEvent) => void (ev.pointerId === e.pointerId && stop(false));
    // Escape puts it back, and closes nothing else.
    const escape = (ev: KeyboardEvent) => {
      if (ev.key !== "Escape") return;
      ev.preventDefault();
      ev.stopPropagation();
      stop(false);
    };
    letGo = () => {
      release();
      still(rows);
      setLift(null);
    };
    window.addEventListener("pointermove", drag);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", cancel);
    window.addEventListener("keydown", escape, true);
    window.addEventListener("scroll", follow, true);
  };
  const key = (e: KeyboardEvent, id: string, name: string) => {
    const by = keyStep(e);
    if (!by || lift()) return;
    e.preventDefault();
    e.stopPropagation();
    const li = (e.currentTarget as HTMLElement).closest<HTMLElement>("li[data-provider]");
    const list = li?.parentElement;
    if (!li || !list) return;
    glide(list, li, () => move(id, name, ids().indexOf(id) + by));
    // The row moved in the page: the focus stays on its grip.
    list.querySelector<HTMLElement>(`:scope > li[data-provider="${id}"] > .us-grip`)?.focus();
  };
  const on = () => ids().length > 1;
  return {
    on,
    at: (id, i) => {
      const l = lift();
      return l ? moveId(ids(), l.id, l.to).indexOf(id) : i;
    },
    lifted: () => !!lift(),
    cls: (id) => {
      if (!on()) return undefined;
      return lift()?.id === id ? "us-grip-r sbx-held" : "us-grip-r";
    },
    list: () => (!on() ? undefined : lift() ? "sbx-order sbx-lifting" : "sbx-order"),
    grip: (id, name) => (
      <Show when={on()}>
        <button
          type="button"
          class="us-grip"
          aria-label={`Reorder ${name()}`}
          aria-keyshortcuts="ArrowUp ArrowDown Alt+ArrowUp Alt+ArrowDown"
          onPointerDown={(e: PointerEvent) => down(e, id, name())}
          onKeyDown={(e: KeyboardEvent) => key(e, id, name())}
        >
          <Ic i="i-grip" class="u-ic" />
        </button>
      </Show>
    ),
  };
}
