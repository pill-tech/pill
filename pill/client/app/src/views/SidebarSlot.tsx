// Views, pinned Deliverables and pinned Wiki docs in the sidebar's own nav list (Sidebar Pages S4, Surface 1): no heading of their own
// (owner-locked), straight after the scope's built-in rows (under Roles in a project, under Usage at Home on the
// desktop, directly under Home on a phone), interleaved by the member's order, at most five rows (three on a phone),
// the one open kept in sight, and `All views (N)` when anything is left out. No badge, no count, no dot on a row. Each
// is a peer of the built-in rows (Hive #22269): its name on their label column, its stroke icon at the row's end where
// their counts sit, never a leading icon that indents it like a child of Roles or Usage. A pinned Wiki doc is one of
// them (never nested under Wiki): it opens its doc in the Wiki, and is the open row while that doc is.
//
// Reordered by drag (a mouse after 4px, a finger after a short hold so a scroll stays a scroll) or by Alt+Arrow on a
// focused row: each move is one `sidebar_page.update_meta` with `before` or `after` (the record works out the rank).

import { For, Show, createMemo, createSignal, onCleanup } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { phone, place } from "../route";
import { announce } from "../shell/Announcer";
import { toast } from "../kit/Toast";
import { ICON_NAMES, ICON_SYMBOLS } from "../sidebar-pages/icons";
import { Ic } from "../ui";
import { iconOf, pinnedIn, reorderOf, slotOf, stepOf, titleOf, viewCap, type ViewRow } from "./model";
import { openView, openViews, useOpenView, useWikiSlugs } from "./data";
import { reorderView } from "./commands";
import { nameDir } from "../hive/provenance";

/** One of the kit's icons (never a picture, never an emoji), in the text colour: the symbol its `<pill-icon>` copies. */
export function ViewIcon(props: { name: string; class?: string }): JSX.Element {
  return <Ic i={ICON_SYMBOLS[props.name] ?? "i-overview"} class={props.class ?? "vw-ic"} />;
}

/**
 * The row a finger holds, once its hold lifts it. A row lets a finger scroll the sidebar (`touch-action: pan-y`), so the
 * first move after the hold would be the browser's pan (it cancels the pointer, and the drag never happens) unless the
 * move is refused as a touch. Chrome settles whether a touch can be refused when it starts, so each row keeps its own
 * non-passive `touchstart` and `touchmove` listener from the moment it is drawn (`noPan`), refusing a move only while
 * it is held: a finger that moves before its hold is up still scrolls.
 */
let holding: HTMLElement | null = null;
function noPan(this: HTMLElement, t: TouchEvent): void {
  if (holding === this && t.cancelable) t.preventDefault();
}
/** Nothing done: there so a touch on a row starts blocking (cancelable), which a `touchmove` listener alone does not do. */
function blocking(): void {}
const keepNoPan = (el: HTMLElement) => {
  el.addEventListener("touchstart", blocking, { passive: false });
  el.addEventListener("touchmove", noPan, { passive: false });
};

/** How far a mouse goes before a row lifts, and how long a finger holds first. */
const DRAG_PX = 4;
const HOLD_MS = 350;

/**
 * The slot's rows, each an `<li>` of the sidebar's nav list. `views` is every View the device holds; the slot reads
 * its own scope from `project`.
 */
export function SidebarSlot(props: { project: string | null; views: Accessor<ViewRow[]> }): JSX.Element {
  // A project's Wiki docs' live slugs: what its pinned Wiki docs open at, and are open at.
  const slugs = useWikiSlugs(() => props.project);
  const open = useOpenView(props.views, slugs);
  // Home on a desktop or an iPad always keeps `All views (N)` (it has no other way to it); a phone's Home has
  // More → Views instead, and draws no list until something is pinned (#12231). A project's `…` menu has no Views: its
  // sidebar draws `All views (N)` whenever the project holds a row the slot leaves out (hidden, suggested or past the
  // cap; alone when nothing is pinned) and nothing at all when it holds none. Search (⌘K) opens Views anytime.
  const slot = createMemo(() =>
    slotOf(props.views(), props.project, viewCap(phone()), open(), !phone() && props.project === null, props.project !== null),
  );
  // The sidebar's whole order, rows past the fold included: a move is worked out against it, so one beside the open
  // row drawn past the fold never skips the rows between (the record ranks against the whole list).
  const order = () => pinnedIn(props.views(), props.project).map((v) => v.id);
  // A drag under way: the row lifted, and where it would land.
  const [lifted, setLifted] = createSignal<string | null>(null);
  const [landing, setLanding] = createSignal<{ id: string; side: "before" | "after" } | null>(null);
  let ending: ((put: boolean) => void) | null = null;
  onCleanup(() => ending?.(false));

  const moved = async (step: { page: string; before?: string; after?: string } | null, v: ViewRow, focusBack: boolean) => {
    if (!step) return;
    const done = await reorderView(step);
    if (!done.ok) return void toast(done.why);
    const at = order().indexOf(v.id);
    announce(`${titleOf(v)} moved to ${at + 1} of ${order().length}`);
    if (focusBack) requestAnimationFrame(() => document.querySelector<HTMLElement>(`.col [data-view="${CSS.escape(v.id)}"]`)?.focus({ preventScroll: true }));
  };

  const onKey = (e: KeyboardEvent, v: ViewRow) => {
    if (!e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
    e.preventDefault();
    void moved(stepOf(order(), v.id, e.key === "ArrowUp" ? -1 : 1), v, true);
  };

  const onDown = (e: PointerEvent, v: ViewRow) => {
    if (e.button !== 0) return;
    ending?.(false);
    const el = e.currentTarget as HTMLElement;
    const id = e.pointerId;
    const startX = e.clientX;
    const startY = e.clientY;
    const finger = e.pointerType === "touch" || e.pointerType === "pen";
    let live = false;
    let held = !finger;
    const timer = finger
      ? setTimeout(() => {
          held = true;
          holding = el;
        }, HOLD_MS)
      : undefined;
    const rows = () => [...document.querySelectorAll<HTMLElement>(".col li.vw-li > [data-view]")];
    const over = (ev: PointerEvent) => {
      if (ev.pointerId !== id) return;
      const dx = ev.clientX - startX;
      const dy = ev.clientY - startY;
      if (!live) {
        // A finger that moves before its hold is a scroll: the drag is never armed.
        if (!held && Math.hypot(dx, dy) > DRAG_PX) return void end(false);
        if (!held || Math.abs(dy) < DRAG_PX) return;
        live = true;
        try {
          el.setPointerCapture(id);
        } catch {
          // an ended pointer: the window still hears it
        }
        setLifted(v.id);
      }
      ev.preventDefault();
      let land: { id: string; side: "before" | "after" } | null = null;
      for (const r of rows()) {
        const other = r.dataset.view!;
        if (other === v.id) continue;
        const box = r.getBoundingClientRect();
        if (ev.clientY >= box.top && ev.clientY <= box.bottom) land = { id: other, side: ev.clientY < box.top + box.height / 2 ? "before" : "after" };
      }
      setLanding(land);
    };
    const end = (put: boolean) => {
      if (ending === end) ending = null;
      clearTimeout(timer);
      window.removeEventListener("pointermove", over);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", cancel);
      window.removeEventListener("keydown", esc, true);
      if (holding === el) holding = null;
      try {
        if (el.hasPointerCapture(id)) el.releasePointerCapture(id);
      } catch {
        // gone with its pointer
      }
      const land = landing();
      const was = live;
      setLifted(null);
      setLanding(null);
      if (!was) return;
      // The press that lifted the row is no click: it never opens the row as well.
      // Only the click that press makes: one let go elsewhere (or ended by Escape) makes none, and the next is the row's.
      const swallow = (c: Event) => (c.preventDefault(), c.stopImmediatePropagation());
      el.addEventListener("click", swallow, { once: true, capture: true });
      setTimeout(() => el.removeEventListener("click", swallow, true), 400);
      if (!put || !land) return;
      const rest = order().filter((x) => x !== v.id);
      const at = rest.indexOf(land.id) + (land.side === "after" ? 1 : 0);
      void moved(reorderOf(order(), v.id, at), v, false);
    };
    const up = (ev: PointerEvent) => ev.pointerId === id && end(true);
    const cancel = (ev: PointerEvent) => ev.pointerId === id && end(false);
    const esc = (ev: KeyboardEvent) => {
      if (ev.key !== "Escape" || !live) return;
      ev.preventDefault();
      ev.stopPropagation();
      end(false);
    };
    ending = end;
    window.addEventListener("pointermove", over, { passive: false });
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", cancel);
    window.addEventListener("keydown", esc, true);
  };

  return (
    <>
      <For each={slot().rows} keyed={(v) => v.id}>
        {(v) => (
          <li class="vw-li" data-lifted={lifted() === v().id ? "" : undefined} data-drop={landing()?.id === v().id ? landing()!.side : undefined}>
            <button
              type="button"
              class="row vw-row"
              data-view={v().id}
              ref={(el: HTMLButtonElement) => keepNoPan(el)}
              aria-current={open() === v().id ? "page" : undefined}
              aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"
              onClick={() => openView(v(), slugs())}
              onKeyDown={(e) => onKey(e, v())}
              onPointerDown={(e) => onDown(e, v())}
            >
              <span class="one" dir={nameDir(titleOf(v()))}>{titleOf(v())}</span>
              <span class="vw-trail" aria-hidden="true">
                <ViewIcon name={iconOf(v(), ICON_NAMES)} />
              </span>
            </button>
          </li>
        )}
      </For>
      <Show when={slot().all !== null}>
        <li class="vw-li vw-all">
          <button type="button" class="row vw-row" aria-current={place().screen.kind === "views" && (place().project ?? null) === props.project ? "page" : undefined} onClick={() => openViews(props.project)}>
            <span class="one" dir="ltr">{`All views (${slot().all})`}</span>
            <span class="vw-trail" aria-hidden="true">
              <Ic i="i-layers" class="vw-ic" />
            </span>
          </button>
        </li>
      </Show>
    </>
  );
}
