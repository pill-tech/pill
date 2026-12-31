// How many rows the hub counts in each of some lists, kept current (`figures.ts`, `Count`): an outcome's open tasks, a
// project's notices. On a working set the device holds only some of a list, so the number is the hub's: a page of the list,
// however short, says how many there are in all. Each list is read once a line; between reads the rows the device holds move
// its number at once.
//
// What the device never held can still come, go or move without a word reaching it. So a list is read again a moment after a
// row of it came or went here (which may be the half of it seen here), and all of them on a return to the window and once a
// minute while it is on screen.

import { createEffect, createSignal, onCleanup, untrack } from "solid-js";
import type { Accessor } from "solid-js";
import type { PageResult } from "@pill/sync";
import { lineReady, link, workingSetActive } from "../sync";
import { changed, counted, follow, readInOrder } from "./figures";
import type { Count, Held } from "./figures";

/** How long a change here waits for more of them before its list is read again. */
const AGAIN_MS = 800;
/** How long after a page a row of its is still taken for the page's doing. */
const BROUGHT_MS = 3 * AGAIN_MS;
/** How often every list is read again while the page is on screen, and the least time between two such reads. */
const ALL_MS = 60_000;
const ALL_LEAST_MS = 30_000;

/** `lists`: in the order they are read. `held`: what the device holds of each. `page`: a page of one, as short as may be. */
export function useCounts(lists: Accessor<readonly string[]>, held: Accessor<Held>, page: (list: string) => Promise<PageResult>): Accessor<ReadonlyMap<string, Count>> {
  const [counts, setCounts] = createSignal<ReadonlyMap<string, Count>>(new Map(), { ownedWrite: true });
  let here = true;
  /** The line each list was asked on: once a line, the last numbers standing until the new ones are in. */
  const asked = new Map<string, number>();
  /** The rows a page brought just now, and when: no news of its list. One that comes back long after is. */
  const brought = new Map<string, number>();
  const byPage = (row: string) => performance.now() - (brought.get(row) ?? -Infinity) < BROUGHT_MS;

  /**
   * The run reading now. One started since takes over what it has not come to yet, and starts once the pages it asked for
   * are in, so never two go on side by side. A line that is gone is not waited for.
   */
  let run = 0;
  let left: readonly string[] = [];
  let reading: { line: number; done: Promise<void> } | null = null;
  const read = (want: readonly string[], rest: readonly string[] = []) => {
    const line = untrack(link);
    const mine = ++run;
    const going = () => here && mine === run && untrack(link) === line;
    const before = reading?.line === line ? reading.done : null;
    left = [...new Set([...want, ...rest])];
    const start = async () => {
      if (before) await before;
      if (!going()) return;
      await readInOrder(
        [...new Set(left)].filter((list) => asked.get(list) !== line),
        async (list) => {
          asked.set(list, line);
          try {
            const got = await page(list);
            for (const r of got.rows) brought.set(String(r.row.id ?? ""), performance.now());
            if (!here || untrack(link) !== line) return;
            setCounts((c) => {
              // Two reads of a list may answer the other way round.
              if ((c.get(list)?.rev ?? 0) > got.rev) return c;
              const now = untrack(held);
              return follow(new Map(c).set(list, counted(got.total, got.rev, now.get(list))), now);
            });
          } catch (err) {
            if (asked.get(list) === line) asked.delete(list);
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
  const on = () => lineReady() && workingSetActive();
  createEffect(
    () => (on() ? { line: link(), key: lists().join() } : null),
    (at, was) => void (at && !(was && was.line === at.line && was.key === at.key) && read(untrack(lists))),
  );

  const again = (want: readonly string[]) => {
    if (!here || !untrack(on)) return;
    for (const list of want) asked.delete(list);
    read(want, left);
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

  let lastAll = performance.now();
  const all = () => {
    if (document.visibilityState === "hidden" || performance.now() - lastAll < ALL_LEAST_MS) return;
    lastAll = performance.now();
    again(untrack(lists));
  };
  window.addEventListener("focus", all);
  document.addEventListener("visibilitychange", all);
  const every = setInterval(all, ALL_MS);
  onCleanup(() => {
    here = false;
    clearTimeout(soon);
    clearInterval(every);
    window.removeEventListener("focus", all);
    document.removeEventListener("visibilitychange", all);
  });
  return counts;
}
