// The threads this page started, kept in memory from Send until the hub's row for each comes (`rev` > 0): the composer
// that sent one goes as the screen moves to the thread, and the thread's own composer knows from here that it was
// started here (its picker keeps its project's places until the thread's own are read: `TargetScope.fresh`).
//
// And the row itself, as it was sent (`row`): the device's own copy of it comes back from the sync worker some 270 ms
// later, and until then the thread's pane had none, so it drew no composer, "Choose a model", no state line and
// "Loading…". `sync.ts` (`rowNow`, `useRow`) answers with this one meanwhile (`drawnRow`): one row for every reader.
// What a reload keeps is the worker's own (`predict.ts`); this never is.

import type { Row } from "@pill/sync";

export interface PendingCreate {
  project: string | null;
  /** The thread's row as it was sent: what `thread.create` makes of it, on what New thread's composer showed at Send. */
  row?: Row;
}

interface Kept {
  sent: PendingCreate;
  /** The hub's row is in: kept only for its title, until the hub names the thread. */
  landed: boolean;
  /** The last row drawn over, and what was drawn: the same row reads as the same object. */
  over?: { held: Row; drawn: Row };
}

// A handful at most is ever waiting: past this, the oldest goes, so nothing builds up over a long session.
export const PENDING_MAX = 16;

const pending = new Map<string, Kept>();
/** Who draws a thread's row now, told as what was sent is let go of (`onPendingGone`). */
const watched = new Map<string, Set<() => void>>();

function drop(id: string): void {
  if (!pending.delete(id)) return;
  for (const fn of [...(watched.get(id) ?? [])]) fn();
}

export function notePendingCreate(id: string, sent: PendingCreate): void {
  if (!id) return;
  pending.delete(id);
  pending.set(id, { sent, landed: false });
  while (pending.size > PENDING_MAX) drop(pending.keys().next().value!);
}

/** Refused, taken back, or its composer gone: nothing of it is drawn from here any more. */
export function forgetPendingCreate(id: string | null | undefined): void {
  if (id) drop(id);
}

/** Told when what `id` was sent with is let go of. Its undo. */
export function onPendingGone(id: string, fn: () => void): () => void {
  const fns = watched.get(id) ?? new Set();
  watched.set(id, fns.add(fn));
  return () => {
    fns.delete(fn);
    if (!fns.size && watched.get(id) === fns) watched.delete(id);
  };
}

const titled = (row: Row | undefined): boolean => typeof row?.title === "string" && !!row.title.trim();

/** The hub's row for `id` is in: what it was sent with is read no more, but its title while the hub has given it none. */
function land(id: string, kept: Kept, row: Row): void {
  kept.landed = true;
  if (titled(row) || !titled(kept.sent.row)) pending.delete(id);
}

/**
 * What `id` was sent with, while the hub has not answered for it: none once its row is the hub's (`rev` > 0, which
 * also forgets it), and none for a thread this page did not start (one opened from a link).
 */
export function pendingCreate(id: string | null | undefined, row: Row | null | undefined): PendingCreate | null {
  if (!id) return null;
  const kept = pending.get(id);
  if (!kept) return null;
  if (row && Number(row.rev) > 0) land(id, kept, row);
  return kept.landed ? null : kept.sent;
}

/** Whether `id` was just started here and its row is known from that alone, the hub's not in yet. */
export const startedHere = (id: string | null | undefined): boolean => {
  const kept = id ? pending.get(id) : undefined;
  return !!kept?.sent.row && !kept.landed;
};

/**
 * Thread `id`'s row as the page draws it, `held` the device's copy of it: the row it was sent as while the copy has none;
 * the copy's once it has one, with what that does not say yet (the model a default gave it, its name) as it was sent.
 * The hub's own row replaces it, but for the name: the hub makes a thread with none and gives it one with its first
 * message, a moment after.
 */
export function drawnRow(id: string, held: Row | null | undefined): Row | null | undefined {
  const kept = pending.get(id);
  const sent = kept?.sent.row;
  if (!kept || !sent) return held;
  if (!held) return kept.landed ? held : sent;
  if (kept.over?.held === held) return kept.over.drawn;
  let drawn: Row;
  if (Number(held.rev) > 0) {
    land(id, kept, held);
    if (titled(held) || !titled(sent)) return held;
    drawn = { ...held, title: sent.title! };
  } else {
    drawn = { ...sent, ...held };
    for (const field of ["title", "model", "harness", "effort", "speed", "target"]) if (!held[field] && sent[field]) drawn[field] = sent[field]!;
  }
  kept.over = { held, drawn };
  return drawn;
}

/** For tests: how many wait. */
export const pendingSize = (): number => pending.size;
