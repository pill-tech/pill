// How many rows the hub counts in each of some lists, kept current (`figures.ts`, `Count`): an outcome's open tasks, a
// project's notices. On a working set the device holds only some of a list, so the number is the hub's: a page of the list,
// however short, says how many there are in all. Each list is read once a line; between reads the rows the device holds move
// its number at once.
//
// What the device never held can still come, go or move without a word reaching it. So a list is read again a moment after a
// row of it came or went here (which may be the half of it seen here), and all of them on a return to the window and once a
// minute while it is on screen. Each read is a page asked of the hub, so the minute's are at most so many, the longest
// unread first, and on a slow line (`lowBandwidth.ts`) no list is read again this way, nor because the line came back, until
// minutes after its last read. One whose page went with its line has not been read: it is as the next is ready.

import { createEffect, createSignal, onCleanup, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { PageResult } from "@pill/sync";
import { lowBandwidth } from "../lowBandwidth";
import { lineReady, link, workingSetActive } from "../sync";
import { TRIES, changed, counted, due, follow, readInOrder } from "./figures";
import type { Count, Held } from "./figures";

/** How long a change here waits for more of them before its list is read again. */
const AGAIN_MS = 800;
/** How long after a page a row of its is still taken for the page's doing. */
const BROUGHT_MS = 3 * AGAIN_MS;
/** How often the lists are read again while the page is on screen, and how many of them at most each time. */
const ALL_MS = 60_000;
const ALL_MOST = 60;
/** How long after it was last asked for a list is read again so, or on a return to the window. */
const LEAST_MS = 30_000;
/** And on a slow line: every fifth time. Short of five minutes, as a list is asked for a little after its time came. */
const LEAST_SLOW_MS = 4.5 * 60_000;

/** `lists`: in the order they are read. `held`: what the device holds of each. `page`: a page of one, as short as may be. */
export function useCounts(lists: Accessor<readonly string[]>, held: Accessor<Held>, page: (list: string) => Promise<PageResult>): Accessor<ReadonlyMap<string, Count>> {
  const [counts, setCounts] = createSignal<ReadonlyMap<string, Count>>(new Map(), { ownedWrite: true });
  let here = true;
  /**
   * The line each list was asked on: once a line, the last numbers standing until the new ones are in. None for one still to
   * be read: wanted again, or its page never came.
   */
  const asked = new Map<string, number>();
  /** When each list was last asked for, its page come or not: by the wall clock, as the other may stand while the device sleeps. */
  const askedAt = new Map<string, number>();
  /** How many reads of each list failed since it was last wanted. */
  const failed = new Map<string, number>();
  /** The rows a page brought just now, and when: no news of its list. One that comes back long after is. */
  const brought = new Map<string, number>();
  const byPage = (row: string) => performance.now() - (brought.get(row) ?? -Infinity) < BROUGHT_MS;

  const on = () => lineReady() && workingSetActive();

  /**
   * The run reading now. One started since takes over what it has not come to yet, and starts once the pages it asked for
   * are in, so never two go on side by side. A line that is gone is not waited for, and with the line not ready a run ends:
   * what it has not read is read as the line is ready again.
   */
  let run = 0;
  let left: readonly string[] = [];
  let reading: { line: number; done: Promise<void> } | null = null;
  const read = (want: readonly string[], rest: readonly string[] = []) => {
    const line = untrack(link);
    for (const list of want) failed.delete(list);
    const mine = ++run;
    const going = () => here && mine === run && untrack(link) === line && untrack(on);
    const before = reading?.line === line ? reading.done : null;
    left = [...new Set([...want, ...rest])];
    const start = async () => {
      if (before) await before;
      if (!going()) return;
      await readInOrder(
        // One the run before gave up on is none of what it left: it waits for its own time.
        [...new Set(left)].filter((list) => asked.get(list) !== line && (failed.get(list) ?? 0) < TRIES),
        async (list) => {
          asked.set(list, line);
          askedAt.set(list, Date.now());
          const missed = () => {
            failed.set(list, (failed.get(list) ?? 0) + 1);
            // A newer line asked for it since: this says nothing of that one.
            if ((asked.get(list) ?? line) !== line) return;
            asked.delete(list);
            // It went with its line: read on the next one, however lately it was asked for.
            if (untrack(link) !== line || !untrack(on)) askedAt.delete(list);
          };
          try {
            const got = await page(list);
            for (const r of got.rows) brought.set(String(r.row.id ?? ""), performance.now());
            if (!here || untrack(link) !== line) return missed();
            setCounts((c) => {
              // Two reads of a list may answer the other way round.
              if ((c.get(list)?.rev ?? 0) > got.rev) return c;
              const now = untrack(held);
              return follow(new Map(c).set(list, counted(got.total, got.rev, now.get(list))), now);
            });
          } catch (err) {
            missed();
            // Tried again by its own run, or, that one over, by the next.
            if (mine !== run) left = [...left, list];
            throw err;
          }
        },
        going,
      );
    };
    reading = { line, done: start() };
  };
  /**
   * How long after it was last asked for a list is read again on a slow line. One still to be read does not wait its
   * minutes out, nor, for `unknown` ms, one with no number yet: nothing is drawn of it until it has one.
   */
  const leastSlow = (list: string, unknown: number) => (!untrack(counts).has(list) ? unknown : asked.has(list) ? LEAST_SLOW_MS : LEAST_MS);
  /** What is read on a new line, or as the lists change, of those not read on this line yet: all, and on a slow one those due. */
  const toRead = () => {
    const all = untrack(lists);
    return untrack(lowBandwidth) ? due(all, askedAt, Date.now(), (list) => leastSlow(list, 0)) : all;
  };

  createEffect(
    () => (on() ? { line: link(), key: lists().join() } : null),
    (at, was) => {
      // The pages a line takes with it fail a moment before it is said to be gone. So one that failed with tries left went
      // with it, as far as is known here, and is read on the next; one given up on before waits for its own time.
      if (!at) for (const [list, times] of failed) if (times < TRIES && !asked.has(list)) askedAt.delete(list);
      if (!at || (was && was.line === at.line && was.key === at.key)) return;
      // What the run before was still to read on this line stays wanted, though a slow line has it not due.
      const now = new Set(untrack(lists));
      read(toRead(), reading?.line === at.line ? left.filter((list) => now.has(list)) : []);
    },
  );

  const again = (want: readonly string[]) => {
    if (!here) return;
    for (const list of want) asked.delete(list);
    // With the line not ready they stay wanted, and are read as it is (`toRead`).
    if (untrack(on)) read(want, left);
  };
  /** The lists a row came to or left here, with the rows that came, until they are read again. */
  let moved: Array<{ list: string; came: string | null }> = [];
  let soon: ReturnType<typeof setTimeout> | undefined;
  createEffect(held, (h) => {
    moved.push(...changed(untrack(counts), h));
    setCounts((c) => follow(c, h));
    if (!moved.length) return;
    clearTimeout(soon);
    soon = setTimeout(() => {
      const now = moved.filter((m) => m.came === null || !byPage(m.came));
      moved = [];
      again([...new Set(now.map((m) => m.list))]);
    }, AGAIN_MS);
  });

  const all = (most?: number) => {
    if (document.visibilityState === "hidden") return;
    const slow = untrack(lowBandwidth);
    const want = due(untrack(lists), askedAt, Date.now(), (list) => (slow ? leastSlow(list, LEAST_MS) : LEAST_MS), most);
    if (want.length) again(want);
  };
  const back = () => all();
  window.addEventListener("focus", back);
  document.addEventListener("visibilitychange", back);
  const every = setInterval(() => all(ALL_MOST), ALL_MS);
  onCleanup(() => {
    here = false;
    clearTimeout(soon);
    clearInterval(every);
    window.removeEventListener("focus", back);
    document.removeEventListener("visibilitychange", back);
  });
  return counts;
}
