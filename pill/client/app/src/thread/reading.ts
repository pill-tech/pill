// Where the member had read to in a thread, and what came since: the seam drawn over it ("New") and the count in the
// head. Pure, so it is tested with no page; `Thread.tsx` draws it, `seen.ts` says up to when it was read.

import { ownMessage } from "./blocks";
import type { Turn } from "./blocks";

/** Where the reader had read to, as the thread is drawn: before which turn it stands and how many replies came after it. */
export interface Seam {
  /** The turn it stands before. */
  key: string;
  /** How many agent replies are under it. */
  count: number;
  /** When the thread was last read (ms). */
  at: number;
  /**
   * When the member's newest message was sent, as the seam was taken, or when what is held of the thread starts if that
   * is later (an older one of theirs, read in since, is no answer). One after it has caught up (`wroteSince`).
   */
  wrote: number;
  /**
   * More came than the window holds: the first of it is above what is held, so the seam has no place yet and `count` is
   * the least it can be. When the newest turn began as it was taken, so what comes later is never counted in
   * (`retakeSeam`).
   */
  cut?: number;
}

/** A thread's last line and the mark read of it are told by two clocks (the hub's row, the piece): this much is the same moment. */
const SAME_MS = 1_500;

const startOf = (t: Turn): number => ("at" in t ? Number(t.at) || 0 : 0);
const endOf = (t: Turn): number => (t.kind === "ag" ? t.end : startOf(t));

/** A message the member (`me`) wrote themselves, on any device. */
const own = (t: Turn, me: string | null): boolean => t.kind === "me" && ownMessage(t.from, me);

/** When the member last wrote in the thread, from any device; 0 where none of it is theirs. */
function lastWrote(turns: readonly Turn[], me: string | null): number {
  let at = 0;
  for (const t of turns) if (own(t, me)) at = Math.max(at, startOf(t));
  return at;
}

/** When the newest of these turns last moved: how far a thread on screen is read as its window is left. */
export const readAsLeft = (turns: readonly Turn[]): number => turns.reduce((at, t) => Math.max(at, endOf(t)), 0);

/**
 * The first turn the member had not read when the thread came on screen (`from`: read up to then), or null: nothing
 * came since, or nothing of the thread was read before (all of it is new, and a seam over it would say nothing). What
 * the member wrote themselves, on any device (`me`), they had read up to. It stands before the message a new reply
 * answers when that is another's and new too.
 *
 * `more`: the thread has older turns than these. All of them new, the seam is then above them (`cut`), to be taken again
 * as they are read in (`retakeSeam`). `upTo`: turns that began later are not counted.
 */
export function seamOf(turns: readonly Turn[], from: number, me: string | null = null, more = false, upTo = Infinity): Seam | null {
  if (!from) return null;
  // Nothing at or above their own last message is new to them.
  let first = turns.length;
  while (first > 0 && !own(turns[first - 1]!, me)) first--;
  const isNew = (t: Turn): boolean => endOf(t) > from + SAME_MS;
  let i = turns.findIndex((t, n) => n >= first && t.kind === "ag" && isNew(t));
  if (i < 0) return null;
  while (i > first && turns[i - 1]!.kind !== "ag" && isNew(turns[i - 1]!)) i--;
  if (i === 0 && !more) return null;
  const seam: Seam = { key: turns[i]!.key, count: turns.slice(i).filter((t) => t.kind === "ag" && startOf(t) <= upTo).length, at: from, wrote: Math.max(lastWrote(turns, me), startOf(turns[0]!)) };
  if (i === 0) seam.cut = Math.min(upTo, startOf(turns[turns.length - 1]!));
  return seam;
}

/**
 * A seam cut by the window (`cut`), taken again over what is held now: in its place once older turns bring the first new
 * one in, with a larger count while they do not. Null once the thread's start is held and all of it is new.
 */
export function retakeSeam(turns: readonly Turn[], seam: Seam, me: string | null, more: boolean): Seam | null {
  if (seam.cut === undefined) return seam;
  const next = seamOf(turns, seam.at, me, more, seam.cut);
  if (!next) return more ? seam : null;
  // Still above: the least it can be never falls, however the window is cut back.
  if (next.cut !== undefined) next.count = Math.max(next.count, seam.count);
  return next.key === seam.key && next.count === seam.count && next.cut === seam.cut ? seam : { ...next, wrote: seam.wrote };
}

/** Whether the member has written in the thread since the seam was taken, on any device: they have caught up, and it goes. */
export const wroteSince = (turns: readonly Turn[], seam: Seam, me: string | null): boolean => lastWrote(turns, me) > seam.wrote;

/** The turns with the seam in its place, as a turn of its own (the long list measures it as any). */
export function withSeam(turns: Turn[], seam: Seam | null): Turn[] {
  if (!seam || seam.cut !== undefined) return turns;
  const i = turns.findIndex((t) => t.key === seam.key);
  if (i <= 0) return turns;
  return [...turns.slice(0, i), { kind: "fresh", key: "fresh", at: seam.at, count: seam.count }, ...turns.slice(i)];
}
