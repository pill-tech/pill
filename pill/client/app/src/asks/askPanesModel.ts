// Which asks the Inbox's column keeps drawn (`AskPanes.tsx`): the one on screen, the next ones made ready out of sight so
// the ask that comes after an answer is only shown, and the one just left until the page is at rest, so letting go of it
// takes nothing from the frame the next one comes in. A pane is drawn for one visit: an ask left is let go of, and opened
// again it is drawn afresh, so nothing one visit did to it is taken for the next one's. Pure: tests drive it.

export interface AskPane {
  readonly id: string;
  /** Tells two visits to the same ask apart. */
  readonly visit: number;
}

export interface AskPanesState {
  /** The panes drawn, in the page's order. One never moves while it is kept: moved, its files would load again. */
  order: readonly AskPane[];
  /** The pane on screen. */
  live: AskPane | null;
  /** The panes left and not yet let go of. */
  left: ReadonlySet<AskPane>;
  visits: number;
}

export const NO_ASK_PANES: AskPanesState = { order: [], live: null, left: new Set(), visits: 0 };

const same = (a: readonly AskPane[], b: readonly AskPane[]) => a.length === b.length && a.every((x, i) => x === b[i]);

/**
 * The panes once `open` is on screen (null: none, and nothing is kept). The one made ready for it is taken as it stands;
 * the one it takes the place of is left.
 */
export function openPane(was: AskPanesState, open: string | null): AskPanesState {
  if (!open) return was.order.length ? { ...NO_ASK_PANES, visits: was.visits } : was;
  if (was.live?.id === open) return was;
  const left = was.live ? new Set([...was.left, was.live]) : was.left;
  const ready = was.order.find((p) => p.id === open && !left.has(p));
  if (ready) return { ...was, live: ready, left };
  const live = { id: open, visit: was.visits + 1 };
  return { order: [live, ...was.order], live, left, visits: live.visit };
}

/**
 * The page is at rest: the panes left are let go of, and `next` (the nearest first) are drawn out of sight, `most` of
 * them; one made ready for an ask that is no longer next goes too. The same object while nothing changed.
 */
export function readyPanes(was: AskPanesState, next: readonly string[], most: number): AskPanesState {
  if (!was.live) return was;
  const want = next.filter((id) => id !== was.live!.id).slice(0, Math.max(0, most));
  const order = was.order.filter((p) => p === was.live || (!was.left.has(p) && want.includes(p.id)));
  let visits = was.visits;
  for (const id of want) if (!order.some((p) => p.id === id)) order.push({ id, visit: ++visits });
  return same(order, was.order) && !was.left.size ? was : { order, live: was.live, left: new Set(), visits };
}
