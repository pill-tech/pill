// A pinned row put in order by a key or by its menu stays in sight, its focus kept: in the sidebar (`SidebarSlot.tsx`)
// and in All views (`ViewsIndex.tsx`). Done as the move is drawn, never as the hub answers: with the line down or slow
// the row is drawn in its new place long before that, and by then the person may be somewhere else.

import { createEffect } from "solid-js";
import type { Accessor } from "solid-js";
import { ensureFieldVisible, scrollPane } from "../shell/scrollWithin";

/**
 * Follows a row of `order` (ids, as drawn) that is about to move: call what this returns as the move is sent, and what
 * that returns once it is over, moved or not. `rowOf` finds a row drawn, in its `<li>`.
 *
 * The row's element is moved with its focus (`moveBefore`), and Chrome then centres one that lands out of sight by
 * itself: the pane is put back where it stood just before, in the same turn, then scrolled only as far as the row needs
 * (in sight, nothing moves). WebKit has no `moveBefore` and drops the focus: it is given back. The row is let go of once
 * its place has changed, or it is in this order no more (another project's sidebar, whose scroll is its own).
 */
export function followMoves(order: Accessor<readonly string[]>, rowOf: (id: string) => HTMLElement | null): (id: string) => () => void {
  let going: { id: string; at: number } | null = null;
  createEffect(
    () => {
      const now = order();
      if (!going) return null;
      const mine = going;
      const at = now.indexOf(mine.id);
      const row = at < 0 ? null : rowOf(mine.id);
      const pane = row && scrollPane(row);
      const active = document.activeElement;
      return { mine, moved: at !== mine.at, row, pane, top: pane?.scrollTop ?? 0, focus: active instanceof HTMLElement && row?.closest("li")?.contains(active) ? active : null };
    },
    (was) => {
      if (!was) return;
      if (was.moved && going === was.mine) going = null;
      if (!was.row) return;
      if (was.pane && was.pane.scrollTop !== was.top) was.pane.scrollTop = was.top;
      if (!was.moved) return;
      if (was.focus && document.activeElement !== was.focus) was.focus.focus({ preventScroll: true });
      ensureFieldVisible(was.row, { margin: 0 });
    },
  );
  return (id) => {
    const mine = { id, at: order().indexOf(id) };
    going = mine;
    // A later move has its own.
    return () => {
      if (going === mine) going = null;
    };
  };
}
