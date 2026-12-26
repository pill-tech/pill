// The order of the cloud sandbox providers as a person moves them (settings/Sandboxes.tsx, on Places and on "Cloud
// sandboxes" alike): the part with no page. The rows and their grips are SandboxOrder.tsx's.

import type { Row } from "@pill/sync";

/** `ids` with `id` moved to stand at `to` (held to the list); the same list when it stands there already. */
export function moveId(ids: readonly string[], id: string, to: number): string[] {
  const from = ids.indexOf(id);
  const at = Math.max(0, Math.min(ids.length - 1, to));
  if (from < 0 || at === from) return [...ids];
  const next = ids.filter((x) => x !== id);
  next.splice(at, 0, id);
  return next;
}

/** A row as it stands with nothing held: its top in the list, and its height. */
export type Rest = { top: number; h: number };

/** The slot a row lifted from `from` is over, moved by `dy`: a neighbour gives way once the held edge passes its middle. */
export function slotOver(rest: readonly Rest[], from: number, dy: number): number {
  const top = rest[from]!.top + dy;
  const end = top + rest[from]!.h;
  return dy > 0
    ? from + rest.slice(from + 1).filter((r) => r.top + r.h / 2 < end).length
    : from - rest.slice(0, from).filter((r) => r.top + r.h / 2 > top).length;
}

/** How far row `i` steps aside for a held row `h` tall, lifted from `from` and over `to`. */
export const asideBy = (i: number, from: number, to: number, h: number): number => (from < to && i > from && i <= to ? -h : to < from && i >= to && i < from ? h : 0);

/** `list` in the order `held` says, while it names exactly the same rows; else as it is (one was added or removed since). */
export function inOrder(list: Row[], held: readonly string[] | null): Row[] {
  if (!held || held.length !== list.length) return list;
  const by = new Map(list.map((p) => [String(p.id), p]));
  const out = held.map((id) => by.get(id)).filter((p): p is Row => p !== undefined);
  return out.length === list.length ? out : list;
}

/** How far a key on a row's grip moves it: up or down one, with Alt or without; 0 for any other key. */
export const keyStep = (e: { key: string; ctrlKey?: boolean; metaKey?: boolean; shiftKey?: boolean }): number =>
  e.ctrlKey || e.metaKey || e.shiftKey ? 0 : e.key === "ArrowUp" ? -1 : e.key === "ArrowDown" ? 1 : 0;
