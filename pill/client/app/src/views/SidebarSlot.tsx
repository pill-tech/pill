// Views, pinned Deliverables and pinned Wiki docs in the sidebar's own nav list (Sidebar Pages S4, Surface 1): no heading of their own
// (owner-locked), straight after the scope's built-in rows (under Roles in a project, under Usage at Home on the
// desktop, directly under Home on a phone), interleaved by the member's order, every pinned one however many (the column
// scrolls), and `All views (N)` when some are hidden or suggested. Each is a peer of the built-in rows (Hive
// #22269), on their own grid (`nvw`): its icon leads it, its name stands on their label column, and what waits in it
// ends it where their counts sit (`ViewBadge`). A badge is its own row's alone: nothing is summed onto `All views (N)`,
// the phone's More or the rail. On a hub that keeps no badges its icon stands at the row's end, as it did before them. A
// pinned Wiki doc is one of them (never nested under Wiki): it opens its doc in the Wiki, and is the open row while
// that doc is.
//
// Reordered by drag (a mouse's own, or a finger's after a short hold so a scroll stays a scroll) or by Alt+Arrow on a
// focused row: each move is one `sidebar_page.update_meta` with `before` or `after` (the record works out the rank).
// On a hub with settings for Views a row has a menu, Customize in it: a right click, the menu key, or a finger held still.
// The same drag off the rows is a reference, as a thread's or an outcome's is (`viewDrag.ts`): dropped on a composer, a
// comment, a project or Home it is attached there, never moved.

import { For, Show, createEffect, createMemo, createSignal } from "solid-js";
import type { Accessor } from "solid-js";
import type { JSX } from "@solidjs/web";
import { hasFeature } from "../features";
import { phone, place } from "../route";
import { announce } from "../shell/Announcer";
import { ensureFieldVisible, scrollPane } from "../shell/scrollWithin";
import { toast } from "../kit/Toast";
import { ICON_NAMES } from "../sidebar-pages/icons";
import { Ic } from "../ui";
import { canCustomize, iconOf, pinnedIn, reorderOf, slotOf, stepOf, titleOf, type ViewRow } from "./model";
import { openView, openViews, useOpenView, useWikiSlugs } from "./data";
import { reorderView } from "./commands";
import { nameDir } from "../hive/nameDir";
import { ViewBadge, ViewIcon, viewBadges } from "./ViewIcon";
import { carriesOurs, pointerRefDrag, readRef } from "../attach/drag";
import type { PointerReorder } from "../attach/drag";
import { endViewDrag, refOfView, startViewDrag } from "./viewDrag";
import "../i18n/catalogs/en/viewRows";
import { t } from "../i18n/t";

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
  // sidebar draws `All views (N)` whenever the project holds a hidden or suggested row (alone when nothing is pinned)
  // and nothing at all when it holds none. Search (⌘K) opens Views anytime.
  const slot = createMemo(() => slotOf(props.views(), props.project, !phone() && props.project === null, props.project !== null));
  // The sidebar's whole order, as drawn: what a move is worked out against.
  const order = createMemo(() => pinnedIn(props.views(), props.project).map((v) => v.id));
  // A drag under way: the row lifted, and where it would land.
  const [lifted, setLifted] = createSignal<string | null>(null);
  const [landing, setLanding] = createSignal<{ id: string; side: "before" | "after" } | null>(null);
  const rowOf = (id: string) => document.querySelector<HTMLElement>(`.col [data-view="${CSS.escape(id)}"]`);
  // The row a key is moving. Its element is moved with its focus (`moveBefore`), and Chrome then centres one that lands
  // out of sight by itself: the column is put back where it stood just before, in the same turn, and `moved` scrolls it
  // only as far as the row needs.
  let going: { id: string } | null = null;
  createEffect(
    () => {
      order();
      const row = going && rowOf(going.id);
      const pane = row ? scrollPane(row) : null;
      return pane && { pane, top: pane.scrollTop };
    },
    (was) => {
      if (was && was.pane.scrollTop !== was.top) was.pane.scrollTop = was.top;
    },
  );
  const moved = async (step: { page: string; before?: string; after?: string } | null, v: ViewRow, focusBack: boolean) => {
    if (!step) return;
    const mine = focusBack ? (going = { id: v.id }) : null;
    // A later key's move has its own.
    const arrived = () => {
      if (mine && going === mine) going = null;
    };
    const done = await reorderView(step);
    if (!done.ok) return arrived(), void toast(done.why);
    const at = order().indexOf(v.id);
    announce(t("viewRows.slot.moved", { title: titleOf(v), at: String(at + 1), total: String(order().length) }));
    if (!focusBack) return;
    requestAnimationFrame(() => {
      arrived();
      const row = rowOf(v.id);
      if (!row) return;
      row.focus({ preventScroll: true });
      // Moved past the column's edge, it is brought just inside it (the column alone scrolls); in sight, nothing moves.
      ensureFieldVisible(row, { margin: 0 });
    });
  };

  const onKey = (e: KeyboardEvent, v: ViewRow) => {
    if (!e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
    e.preventDefault();
    void moved(stepOf(order(), v.id, e.key === "ArrowUp" ? -1 : 1), v, true);
  };

  /** The lifted row put where its line stands, among the whole order; nowhere, where there is no line. */
  const put = (id: string) => {
    const land = landing();
    const v = slot().rows.find((x) => x.id === id);
    if (!v || !land || land.id === id) return;
    const rest = order().filter((x) => x !== id);
    const at = rest.indexOf(land.id);
    if (at < 0) return;
    void moved(reorderOf(order(), id, at + (land.side === "after" ? 1 : 0)), v, false);
  };
  const letGo = () => {
    setLifted(null);
    setLanding(null);
  };
  /** Where the lifted row would land at `y` over a row: above its middle or below; on itself, nowhere. */
  const landOn = (moving: string, row: HTMLElement | null | undefined, y: number) => {
    const id = row?.querySelector<HTMLElement>(":scope > [data-view]")?.dataset.view;
    if (!row || !id) return;
    const box = row.getBoundingClientRect();
    setLanding(id === moving ? null : { id, side: y < box.top + box.height / 2 ? "before" : "after" });
  };
  // The browser's own drag under this event is one of these rows': the reference it carries, or (a row with none) one of
  // the page's own that carries none. Never the signal alone, which a lift called off with no `dragend` leaves set, and
  // never by `VIEW_DRAG` in its `types`, which WebKit may leave out (`Sidebar.tsx` `isDragOf`).
  const ours = (e: DragEvent): string | null => {
    const v = slot().rows.find((x) => x.id === lifted());
    if (!v || !carriesOurs(e)) return null;
    const [held, own] = [readRef(e), refOfView(v)];
    return (held ? held.kind === own?.kind && held.id === own.id : !own) ? v.id : null;
  };
  // The same order on the pointer (iPadOS, a finger held): over the rows the line shows where it lands, and it is put
  // there; off them the drag is a reference again.
  const pointerOrder = (li: HTMLElement, moving: string): PointerReorder | null => {
    if (order().length < 2) return null;
    const over = (x: number, y: number): boolean => {
      const hit = document.elementFromPoint(x, y);
      const row = hit?.closest<HTMLElement>("li.vw-li:not(.vw-all)");
      const mine = !!row && row.parentElement === li.parentElement;
      if (mine) landOn(moving, row, y);
      else setLanding(null);
      return mine;
    };
    return {
      start: () => setLifted(moving),
      move: over,
      drop: (x, y) => {
        if (!over(x, y)) return false;
        put(moving);
        return true;
      },
      cancel: letGo,
      scroller: () => li.closest<HTMLElement>(".col") ?? null,
    };
  };

  return (
    <>
      <For each={slot().rows} keyed={(v) => v.id}>
        {(v) => (
          // The row drags whole: put in order over the rows, a reference anywhere else (a composer, a comment, a project). One
          // with neither (alone, on a hub that takes no View) is no drag at all.
          <li
            class="vw-li"
            draggable={order().length > 1 || refOfView(v()) !== null ? "true" : "false"}
            data-lifted={lifted() === v().id ? "" : undefined}
            data-drop={landing()?.id === v().id ? landing()!.side : undefined}
            ref={(li: HTMLLIElement) => pointerRefDrag(li, { ref: () => refOfView(v()), reorder: () => pointerOrder(li, v().id) })}
            onDragStart={(e) => {
              startViewDrag(e, v());
              setLifted(v().id);
            }}
            onDragEnd={() => {
              endViewDrag();
              letGo();
            }}
            onDragOver={(e) => {
              const moving = ours(e);
              if (!moving || order().length < 2) return;
              e.preventDefault();
              e.stopPropagation();
              if (e.dataTransfer) e.dataTransfer.dropEffect = "move";
              landOn(moving, e.currentTarget, e.clientY);
            }}
            onDragLeave={(e) => {
              // Off the rows: no line, the drag a reference again. From one part of a row to another, or on to the next
              // row (its own `dragover` says where), it stays.
              if (!(e.relatedTarget as Element | null)?.closest?.("li.vw-li:not(.vw-all)")) setLanding(null);
            }}
            onDrop={(e) => {
              const moving = ours(e);
              if (!moving) return;
              e.preventDefault();
              e.stopPropagation();
              put(moving);
              // Put in order, the row may be drawn anew before its `dragend`: the drag is over here too.
              endViewDrag();
              letGo();
            }}
          >
            <button
              type="button"
              class={viewBadges() ? "row nvw vw-row" : "row vw-row"}
              data-view={v().id}
              // Its menu (a right click, the menu key, a finger held): kit/ContextMenuHost.tsx `forView`.
              data-view-menu={hasFeature("view_customize") && canCustomize(v()) ? "" : undefined}
              aria-current={open() === v().id ? "page" : undefined}
              aria-keyshortcuts="Alt+ArrowUp Alt+ArrowDown"
              onClick={() => openView(v(), slugs())}
              onKeyDown={(e) => onKey(e, v())}
            >
              <Show when={viewBadges()}>
                <ViewIcon name={iconOf(v(), ICON_NAMES)} own={v().own} class="ic" place="nvi" />
              </Show>
              <span class="one" dir={nameDir(titleOf(v()))}>{titleOf(v())}</span>
              <Show
                when={viewBadges()}
                fallback={
                  <span class="vw-trail" aria-hidden="true">
                    <ViewIcon name={iconOf(v(), ICON_NAMES)} />
                  </span>
                }
              >
                <ViewBadge badge={v().badge} />
              </Show>
            </button>
          </li>
        )}
      </For>
      <Show when={slot().all !== null}>
        <li class="vw-li vw-all">
          <button type="button" class={viewBadges() ? "row nvw vw-row" : "row vw-row"} aria-current={place().screen.kind === "views" && (place().project ?? null) === props.project ? "page" : undefined} onClick={() => openViews(props.project)}>
            <Show when={viewBadges()}>
              <Ic i="i-layers" class="ic nvi" />
            </Show>
            <span class="one" dir="ltr">{t("viewRows.slot.allCount", { n: String(slot().all) })}</span>
            <Show when={!viewBadges()}>
              <span class="vw-trail" aria-hidden="true">
                <Ic i="i-layers" class="vw-ic" />
              </span>
            </Show>
          </button>
        </li>
      </Show>
    </>
  );
}
