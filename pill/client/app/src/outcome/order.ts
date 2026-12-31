// Outcomes put in order by hand, worked out with no page: where a row held lands, and where a key or the Move menu takes
// it. The order is the priority (`outcome.reorder`).

/** A row as it is laid out in its list now: its top and its height, whatever it is still sliding from. */
export interface Laid {
  id: string;
  top: number;
  height: number;
}

/** The ids with `id` at place `to`, held within the list. */
export function moveId(ids: readonly string[], id: string, to: number): string[] {
  if (!ids.includes(id)) return [...ids];
  const next = ids.filter((x) => x !== id);
  next.splice(Math.max(0, Math.min(next.length, to)), 0, id);
  return next;
}

/**
 * The order with the row `moving` let go at `y` (the list's own coordinates). `rows`: as laid out now, the row held among
 * them. Over itself nothing changes; past the middle of another it goes after it, else before it; above the first it is
 * first and below the last it is last. Asked again with the rows it made and the same `y` it answers the same, whatever
 * their heights: a row that gave way is not asked to give way back.
 */
export function landingAt(rows: readonly Laid[], moving: string, y: number): string[] {
  const ids = rows.map((r) => r.id);
  const over = rows.find((r) => y < r.top + r.height);
  if (!over) return moveId(ids, moving, ids.length);
  if (over.id === moving) return ids;
  const rest = ids.filter((id) => id !== moving);
  return moveId(ids, moving, rest.indexOf(over.id) + (y > over.top + over.height / 2 ? 1 : 0));
}

/** `rows` in the order `ids` says; those it does not name keep their own order, after them. */
export function inOrder<T>(rows: readonly T[], ids: readonly string[] | null, idOf: (row: T) => string): T[] {
  if (!ids) return [...rows];
  const by = new Map(rows.map((r) => [idOf(r), r]));
  const named = new Set(ids);
  return [...ids.flatMap((id) => (by.has(id) ? [by.get(id)!] : [])), ...rows.filter((r) => !named.has(idOf(r)))];
}

/** What the Move menu and the keys on a row's handle do. */
export const MOVES = ["top", "up", "down", "bottom"] as const;
export type Move = (typeof MOVES)[number];

/** Where a move takes the row at `at` of `of`: null where it would do nothing. */
export function movedTo(move: Move, at: number, of: number): number | null {
  const to = move === "top" ? 0 : move === "up" ? at - 1 : move === "down" ? at + 1 : of - 1;
  return at < 0 || to < 0 || to >= of || to === at ? null : to;
}

const KEYS: Readonly<Record<string, Move>> = { ArrowUp: "up", ArrowDown: "down", Home: "top", End: "bottom" };

/** The move a key on a row's handle asks for; none with a modifier held, which is the browser's or the app's. */
export function moveOfKey(e: Pick<KeyboardEvent, "key" | "altKey" | "ctrlKey" | "metaKey" | "shiftKey">): Move | null {
  return e.altKey || e.ctrlKey || e.metaKey || e.shiftKey ? null : (KEYS[e.key] ?? null);
}
