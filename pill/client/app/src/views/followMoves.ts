// A pinned row put in order by a key or by its menu stays in sight, its focus kept: in the sidebar (`SidebarSlot.tsx`)
// and in All views (`ViewsIndex.tsx`). Done as the move is drawn, never as the hub answers: with the line down or slow
// the row is drawn in its new place long before that, and by then the person may be somewhere else.

import { createEffect } from "solid-js";
import type { Accessor } from "solid-js";
import { ensureFieldVisible, scrollPane } from "../shell/scrollWithin";

/** Whether any of `row` shows in `pane`. */
function shows(row: HTMLElement, pane: HTMLElement): boolean {
  const [r, p] = [row.getBoundingClientRect(), pane.getBoundingClientRect()];
  return r.bottom > p.top && r.top < p.bottom;
}

/**
 * Follows a row of `order` (ids, as drawn) that is about to move: call what this returns as the move is sent, and what
 * that returns once the hub has answered, taken or refused. `rowOf` finds a row drawn, in its `<li>`.
 *
 * The row's element is moved with its focus (`moveBefore`), and Chrome then centres one that lands out of sight by
 * itself: the pane is put back where it stood just before, in the same turn, then scrolled only as far as the row needs
 * (in sight, nothing moves). WebKit has no `moveBefore` and drops the focus: it is given back.
 *
 * Followed as the move is drawn, and again if its place changes before the move is over: a move the hub refuses is drawn
 * back. By then the person may be somewhere else, so that is followed only from a row that still has the focus and was in
 * sight. The row is let go of once its move is over, as another is moved, or as it is in this order no more (another
 * project's sidebar, whose scroll is its own).
 */
export function followMoves(order: Accessor<readonly string[]>, rowOf: (id: string) => HTMLElement | null): (id: string) => () => void {
  let going: { id: string; at: number; drawn: boolean } | null = null;
  createEffect(
    () => {
      const now = order();
      if (!going) return null;
      const mine = going;
      const at = now.indexOf(mine.id);
      const row = at < 0 ? null : rowOf(mine.id);
      const pane = row && scrollPane(row);
      const active = document.activeElement;
      const focus = active instanceof HTMLElement && row?.closest("li")?.contains(active) ? active : null;
      return { mine, at, row, pane, top: pane?.scrollTop ?? 0, focus, here: !mine.drawn || !!(focus && row && pane && shows(row, pane)) };
    },
    (was) => {
      if (!was) return;
      const { mine, at, row, pane, focus } = was;
      const moved = at !== mine.at;
      if (moved) [mine.at, mine.drawn] = [at, true];
      if (at < 0 && going === mine) going = null;
      if (!row) return;
      if (pane && pane.scrollTop !== was.top) pane.scrollTop = was.top;
      if (!moved) return;
      if (focus && document.activeElement !== focus) focus.focus({ preventScroll: true });
      if (was.here) ensureFieldVisible(row, { margin: 0 });
    },
  );
  return (id) => {
    const mine = { id, at: order().indexOf(id), drawn: false };
    going = mine;
    // What the answer changes (a refused move drawn back, one not drawn ahead of the hub) comes in the engine's next
    // message, which a frame may come before: let go of a frame after that. A later move has its own.
    return () =>
      void requestAnimationFrame(() =>
        requestAnimationFrame(() => {
          if (going === mine) going = null;
        }),
      );
  };
}
