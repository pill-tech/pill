// How the open tasks of a project's outcomes stand, each with its parts' at any depth, and how many are open in all. Pure:
// `useFigures.ts` reads the rows, `useCounts.ts` asks the hub.
//
// A device may hold only some of a project's open tasks (a working set), but always every one an agent works on, every one
// stuck and every one on a member (the hub's `working_set_items`). So how many are active, stuck or on the member is right at
// once, and how many are open is not known until the hub has said it: a page of an outcome's
// tasks says how many match in all, however short the page. Until every one of an outcome's lists has said so its open
// count is null, and none is drawn: a number that is only what the device happens to hold is never shown as the count.

import type { Row } from "@pill/sync";
import type { Tally } from "../glance/model";
import type { Stand } from "./stand";

/** An outcome's tasks; `open` is null until it is known. */
export type Figure = Omit<Tally, "open"> & { open: number | null };

const id = (v: unknown): string => (typeof v === "string" ? v : "");
const live = (o: Row): boolean => o.state === "open" || o.state === "later";

/** The outcome at the top of each one, by id: itself, for one that is no part. */
export function topOf(outcomes: readonly Row[]): Map<string, string> {
  const parent = new Map(outcomes.map((o) => [id(o.id), id(o.parent)]));
  const top = new Map<string, string>();
  for (const start of parent.keys()) {
    const seen = new Set<string>();
    let at = start;
    // A parent not held here, or a loop, ends the climb.
    for (let up = parent.get(at); up && parent.has(up) && !seen.has(up); up = parent.get(at)) seen.add((at = up));
    top.set(start, at);
  }
  return top;
}

/** The lists whose counts make up each of `tops`' own: it, then its open and later parts at any depth. In `tops`' order. */
export function listsOf(outcomes: readonly Row[], tops: readonly string[]): Map<string, string[]> {
  const top = topOf(outcomes);
  const out = new Map(tops.map((t) => [t, [t]]));
  for (const o of outcomes) {
    const t = top.get(id(o.id))!;
    if (t !== o.id && live(o)) out.get(t)?.push(id(o.id));
  }
  return out;
}

/** How many of each outcome's parts, its own alone, are open or put off for later. */
export function partsOf(outcomes: readonly Row[]): Map<string, number> {
  const n = new Map<string, number>();
  for (const o of outcomes) if (o.parent && live(o)) n.set(id(o.parent), (n.get(id(o.parent)) ?? 0) + 1);
  return n;
}

/** The tasks held, tallied under the outcome at the top of each one's (`""`: in none), in one pass over them. */
export function rollUp(outcomes: readonly Row[], owed: readonly Row[], stand: (item: Row) => Stand): Map<string, Tally> {
  const top = topOf(outcomes);
  const out = new Map<string, Tally>();
  for (const i of owed) {
    const of = id(i.outcome);
    const key = top.get(of) ?? of;
    let t = out.get(key);
    if (!t) out.set(key, (t = { open: 0, active: 0, you: 0, stuck: 0 }));
    t.open++;
    const s = stand(i);
    if (s === "moving") t.active++;
    else if (s === "you" || s === "stuck") t[s]++;
  }
  return out;
}

/** The outcome at the top of what each thread has taken up, by thread: its place in `ranked`, from 1. The first of several. */
export function ranksOn(outcomes: readonly Row[], owed: readonly Row[], ranked: readonly string[]): Map<string, number> {
  const top = topOf(outcomes);
  const at = new Map(ranked.map((o, i) => [o, i + 1]));
  const out = new Map<string, number>();
  for (const i of owed) {
    const thread = id((i.claim as Row | null | undefined)?.thread);
    const n = thread ? at.get(top.get(id(i.outcome)) ?? "") : undefined;
    if (n !== undefined && n < (out.get(thread) ?? Infinity)) out.set(thread, n);
  }
  return out;
}

/** One list's count as the hub said it, kept current since: which of its tasks the device held, and the revision it was said at. */
export interface Count {
  total: number;
  rev: number;
  known: ReadonlySet<string>;
}

/** The open tasks held, by the outcome each is in, with the revision each was made at. */
export type Held = ReadonlyMap<string, ReadonlyMap<string, number>>;

export function heldBy(owed: readonly Row[]): Held {
  const out = new Map<string, Map<string, number>>();
  for (const i of owed) {
    const of = id(i.outcome);
    let at = out.get(of);
    if (!at) out.set(of, (at = new Map()));
    at.set(id(i.id), Number(i.created_rev ?? 0));
  }
  return out;
}

/** What the hub said of a list at `rev`, beside what of it the device holds: a task made since is one more (`follow`). */
export function counted(total: number, rev: number, held: ReadonlyMap<string, number> | undefined): Count {
  return { total, rev, known: new Set([...(held ?? [])].filter(([, made]) => made <= rev).map(([i]) => i)) };
}

/**
 * The counts as the tasks held come and go. One known to a list that is there no more was closed or moved out: one fewer.
 * One not known to it is one more when it was made since, or was in another list; else it was counted already, and only
 * now came to the device (an agent took it up). The same map back when nothing changed.
 */
export function follow(counts: ReadonlyMap<string, Count>, held: Held): ReadonlyMap<string, Count> {
  let out: Map<string, Count> | null = null;
  for (const [list, c] of counts) {
    const now = held.get(list);
    const gone = [...c.known].filter((i) => !now?.has(i));
    const come = [...(now ?? [])].filter(([i]) => !c.known.has(i));
    if (!gone.length && !come.length) continue;
    const more = come.filter(([i, made]) => made > c.rev || [...counts.values()].some((x) => x !== c && x.known.has(i))).length;
    const known = new Set(c.known);
    for (const i of gone) known.delete(i);
    for (const [i] of come) known.add(i);
    (out ??= new Map(counts)).set(list, { total: Math.max(known.size, c.total - gone.length + more), rev: c.rev, known });
  }
  return out ?? counts;
}

/**
 * What came to or left the counted lists since (`came`: the row that did; null, one that left): each a list to be read
 * again. A row seen here may be half of what happened: one closed and opened again, or moved from a list it was not held in.
 */
export function changed(counts: ReadonlyMap<string, Count>, held: Held): Array<{ list: string; came: string | null }> {
  const out: Array<{ list: string; came: string | null }> = [];
  for (const [list, c] of counts) {
    const now = held.get(list);
    if ([...c.known].some((i) => !now?.has(i))) out.push({ list, came: null });
    for (const i of now?.keys() ?? []) if (!c.known.has(i)) out.push({ list, came: i });
  }
  return out;
}

const NONE: Tally = { open: 0, active: 0, you: 0, stuck: 0 };

/**
 * An outcome's figure. `whole`: the device holds every open task, so what it holds is the count. Else its lists' counts
 * together, once each of them is in.
 */
export function figureOf(held: Tally | undefined, lists: readonly string[], counts: ReadonlyMap<string, Count>, whole: boolean): Figure {
  const t = held ?? NONE;
  if (whole) return t;
  const said = lists.map((l) => counts.get(l)?.total);
  return { ...t, open: said.includes(undefined) ? null : Math.max(t.open, said.reduce<number>((a, b) => a + b!, 0)) };
}

/**
 * Which of `lists` to read again: those last asked for (`askedAt`) at least its `least` ms before `now`, or never, the longest
 * ago first and else in their order; at most `most` of them, so the ones left out come first the next time. A time after
 * `now` says nothing (the clock was set back): as never.
 */
export function due(lists: readonly string[], askedAt: ReadonlyMap<string, number>, now: number, least: (list: string) => number, most = Infinity): string[] {
  const at = (list: string) => {
    const t = askedAt.get(list);
    return t === undefined || t > now ? -Infinity : t;
  };
  const old = [...new Set(lists)].filter((list) => now - at(list) >= least(list));
  return old.sort((a, b) => (at(a) === at(b) ? 0 : at(a) - at(b))).slice(0, most);
}

/** Lists read at once: enough to be quick, few enough that what else the screen asks is not kept waiting. */
export const READS = 4;

/** How often a list that fails is read in all, before it is given up on. */
export const TRIES = 3;

/** Reads each of `lists`, in order, `READS` at a time, until `going` says no. One that fails is tried again after the rest (`TRIES`). */
export async function readInOrder(lists: readonly string[], read: (list: string) => Promise<void>, going: () => boolean): Promise<void> {
  const queue = lists.map((list) => ({ list, tries: 0 }));
  const next = async (): Promise<void> => {
    for (let q = queue.shift(); q && going(); q = queue.shift()) {
      try {
        await read(q.list);
      } catch {
        if (++q.tries < TRIES) queue.push(q);
      }
    }
  };
  await Promise.all(Array.from({ length: READS }, next));
}
