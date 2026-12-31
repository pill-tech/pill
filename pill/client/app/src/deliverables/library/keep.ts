// Whose turn it is to be read, what is kept of what was, and which failures are only of the moment. Pure but for promises.

import { heldAt, picturesOf, type Family, type Specimen } from "./specimen";

export type Lane = "light" | "heavy";
/** Read one at a time: what opens an engine, a player or a WebGL context. */
const HEAVY = new Set<Family>(["folio", "deck", "film", "model"]);
/** A picture past this is decoded alone too: a few 40-megapixel photos at once are more than a phone's memory. */
const PICTURE_ALONE = 3 << 20;
export const laneOf = (family: Family, size: number): Lane => (HEAVY.has(family) || (family === "picture" && size > PICTURE_ALONE) ? "heavy" : "light");
/** How many of a lane are read at once. */
const AT_ONCE: Record<Lane, number> = { light: 4, heavy: 1 };

/** A file not read this time (the line dropped, its address ran out, an engine that did not start): worth reading again. */
export class Unread extends Error {}
/** How a browser says a read, or a part of the app, did not come: a `TypeError`, as any slip over a damaged file is. */
const LINE = /failed to fetch|network|load failed|importing a module|dynamically imported/i;
/** Whether a failure is of the moment and not of the file, so what is drawn in its place is never kept as the file's own. */
export const passing = (e: unknown): boolean => e instanceof Unread || (e instanceof TypeError && LINE.test(e.message)) || (e instanceof Error && /Unavailable|AddressGone|RangeAborted/.test(e.name + e.constructor.name));

/** `run`'s answer, or `Unread` once it has taken `ms`: nothing that hangs holds what waits behind it. */
export function within<T>(ms: number, run: () => Promise<T>): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  return Promise.race([run(), new Promise<never>((_, no) => (timer = setTimeout(() => no(new Unread("Not read in time")), ms)))]).finally(() => clearTimeout(timer));
}

interface Waiting {
  run: () => Promise<void>;
  signal: AbortSignal;
}
/** Turns in the order asked, which is the order on the page; one whose tile has gone is passed over. */
export function turns(atOnce: Record<Lane, number> = AT_ONCE) {
  const waiting: Record<Lane, Waiting[]> = { light: [], heavy: [] };
  const busy: Record<Lane, number> = { light: 0, heavy: 0 };
  const next = (lane: Lane) => {
    while (busy[lane] < atOnce[lane]) {
      const w = waiting[lane].shift();
      if (!w) return;
      if (w.signal.aborted) continue;
      busy[lane]++;
      void w.run().finally(() => (busy[lane]--, next(lane)));
    }
  };
  return {
    take<T>(lane: Lane, signal: AbortSignal, run: () => Promise<T>): Promise<T> {
      return new Promise<T>((ok, no) => {
        const stop = () => no(new DOMException("Aborted", "AbortError"));
        if (signal.aborted) return stop();
        signal.addEventListener("abort", stop, { once: true });
        waiting[lane].push({ signal, run: () => run().then(ok, no) });
        next(lane);
      });
    },
    waiting: () => waiting.light.length + waiting.heavy.length,
  };
}

/**
 * The pictures made while one file is read. Until the reading ends each is held here; `keep` leaves them to what was read,
 * `spill` lets every one go (the file failed, or its tile has gone). One made after either (by work that outlived its
 * turn) is let go as it comes.
 */
export function tray(drop: (url: string) => void = (u) => URL.revokeObjectURL(u)) {
  const made = new Set<string>();
  let over = false;
  return {
    hold(url: string): string {
      if (over) {
        drop(url);
        throw new DOMException("Aborted", "AbortError");
      }
      made.add(url);
      return url;
    },
    keep(s: Specimen): void {
      over = true;
      const used = new Set(picturesOf(s));
      for (const u of made) if (!used.has(u)) drop(u);
      made.clear();
    },
    spill(): void {
      over = true;
      for (const u of made) drop(u);
      made.clear();
    },
  };
}

/** The most specimens kept: about twelve screens of tiles. Each holds a few KB of words, or one small picture. */
export const KEPT_MOST = 240;
/** The most their own addresses hold together, where a browser gives a drawing's whole file for its picture. */
export const HELD_MOST = 32 << 20;

/** Specimens by revision, the longest unseen let go first; never one a tile is drawing (`hold`). */
export function shelf(most = KEPT_MOST, drop: (url: string) => void = (u) => URL.revokeObjectURL(u), heldMost = HELD_MOST) {
  const kept = new Map<string, { s: Specimen; held: number }>();
  let weight = 0;
  const trim = () => {
    for (const [key, v] of kept) {
      if (kept.size <= most && weight <= heldMost) return;
      if (v.held > 0) continue;
      kept.delete(key);
      weight -= heldAt(v.s);
      for (const u of picturesOf(v.s)) drop(u);
    }
  };
  return {
    /** The specimen kept under `key`, held until the function it comes with is called. */
    hold(key: string): { s: Specimen; letGo: () => void } | null {
      const v = kept.get(key);
      if (!v) return null;
      kept.delete(key);
      kept.set(key, v);
      v.held++;
      let gone = false;
      return { s: v.s, letGo: () => void (gone || ((gone = true), v.held--, trim())) };
    },
    keep(key: string, s: Specimen): void {
      const was = kept.get(key);
      // Read twice at once (one file in two lists): the first stands, the second's pictures go.
      if (was) return picturesOf(s).forEach((u) => !picturesOf(was.s).includes(u) && drop(u));
      kept.set(key, { s, held: 0 });
      weight += heldAt(s);
      // Held as it comes in: what is let go for it is what was there before it.
      kept.get(key)!.held++;
      trim();
      kept.get(key)!.held--;
    },
    size: () => kept.size,
  };
}

/** The most files kept shut in a tab. */
const SHUT_MOST = 200;

/**
 * The files being opened now, written down where a tab that stops keeps it (`sessionStorage`): what was still open when
 * the app came to an end without a word is not opened again in this tab, and is said by its kind. Whatever stopped the
 * app was one of them, so a file that stops it does so once. `rest` before the app is left as it should be (another page,
 * a reload, put away by a phone), which is no fault of theirs.
 */
export function watch(store: () => Pick<Storage, "getItem" | "setItem"> | null, name = "pill.deliverables.opening") {
  const open = new Map<string, number>();
  let resting = false;
  const get = (): { open: string[]; shut: string[] } => {
    try {
      const got = JSON.parse(store()?.getItem(name) ?? "{}") as { open?: unknown; shut?: unknown } | null;
      const names = (v: unknown) => (Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : []);
      return { open: names(got?.open), shut: names(got?.shut) };
    } catch {
      return { open: [], shut: [] };
    }
  };
  const was = get();
  const shut = new Set([...was.shut, ...was.open].slice(-SHUT_MOST));
  const write = () => {
    try {
      store()?.setItem(name, JSON.stringify({ open: resting ? [] : [...open.keys()], shut: [...shut] }));
    } catch {
      // Nothing is kept here (a private window): nothing is known of the last time.
    }
  };
  if (was.open.length) write();
  return {
    /** Whether the app stopped while this file was being opened. */
    shut: (key: string): boolean => shut.has(key),
    /** `run`, written down for as long as it takes. */
    async during<T>(key: string, run: () => Promise<T>): Promise<T> {
      open.set(key, (open.get(key) ?? 0) + 1);
      write();
      try {
        return await run();
      } finally {
        const n = open.get(key)! - 1;
        if (n) open.set(key, n);
        else open.delete(key);
        write();
      }
    },
    rest(yes: boolean): void {
      resting = yes;
      write();
    },
  };
}

/** Longer than this to draw one small picture, and the app was held up for it: it is not drawn a second time. */
export const SLOW_MS = 2_000;
/** What a trial may take before another is made to tell why, and before it is known without one; and what the last may. */
const [TRIAL_MS, TRIAL_MOST_MS, LAST_MOST_MS] = [35, 700, 1_500];

/**
 * Whether a drawing `whole` across is soon drawn, by how long `trial` takes to draw it `side` across, and, if that is not
 * soon done, at twice that. What takes four times as long there (a filter, a layer laid over others) takes as many times
 * longer as the whole is larger; what takes the same (a great many small lines) will not. A moment's delay looks like a
 * little of the first and comes to seconds, so where the two are near each other a third, larger, says which it was.
 */
export async function foretold(trial: (side: number) => Promise<number>, side: number, whole: number): Promise<boolean> {
  /** How long it takes `times` wider than at the first of two trials, the second twice as wide. */
  const willTake = (first: number, second: number, times: number) => first + (Math.max(0, second - first) / 3) * (times * times - 1);
  const times = whole / side;
  const small = await trial(side);
  if (small <= TRIAL_MS) return true;
  if (small > TRIAL_MOST_MS) return false;
  const twice = await trial(side * 2);
  if (willTake(small, twice, times) <= SLOW_MS) return true;
  if (times <= 4 || twice > small * 2.5 || willTake(small, twice, 4) > LAST_MOST_MS) return false;
  return willTake(twice, await trial(side * 4), times / 2) <= SLOW_MS;
}

/** The most files known to be slow, on this device: the ones longest unasked for go first. */
const SLOW_MOST = 64;

/** A drawing that took too long: what came of it is not shown, as it will not be made again. */
export class Slow extends Error {}

/**
 * The drawings and web pages that held the app up as they were drawn, kept on this device (`localStorage`), so each does
 * so once and not once a tab or once a start. One that never came to its end is known by having been begun: it is
 * written down before it is drawn, with the time, and taken off again after. One drawn where it holds up nothing, and
 * stopped there (`offstage.ts`), is kept with them (`mark`): it would take as long again.
 */
export function slowly(store: () => Pick<Storage, "getItem" | "setItem"> | null, now: () => number = () => Date.now(), name = "pill.deliverables.slow") {
  /** What this tab is drawing now. `away`: the time it takes from here on says nothing of it (the app was put away). `late`: it had taken too long before that. */
  const mine = new Map<string, { at: number; away: boolean; late: boolean }>();
  let resting = false;
  /** Read again each time: another tab writes here too. What was begun and is long past its time is slow. */
  const get = (): { slow: string[]; begun: [string, number][] } => {
    try {
      const got = JSON.parse(store()?.getItem(name) ?? "{}") as { slow?: unknown; begun?: unknown } | null;
      const slow = Array.isArray(got?.slow) ? got.slow.filter((x): x is string => typeof x === "string") : [];
      const begun = Array.isArray(got?.begun) ? got.begun.filter((x): x is [string, number] => Array.isArray(x) && typeof x[0] === "string" && typeof x[1] === "number") : [];
      const over = begun.filter(([key, at]) => !mine.has(key) && Math.abs(now() - at) > SLOW_MS).map(([key]) => key);
      return { slow: [...slow.filter((k) => !over.includes(k)), ...over], begun: begun.filter(([key]) => !over.includes(key)) };
    } catch {
      return { slow: [], begun: [] };
    }
  };
  const put = ({ slow, begun }: ReturnType<typeof get>) => {
    try {
      store()?.setItem(name, JSON.stringify({ slow: slow.slice(-SLOW_MOST), begun: begun.slice(-SLOW_MOST) }));
    } catch {
      // Nothing is kept here (a private window, a full one): the tab's own word (`watch`) is all there is.
    }
  };
  const begin = (key: string, at: number) => {
    const was = get();
    put({ slow: was.slow, begun: [...was.begun.filter(([k]) => k !== key), [key, at]] });
  };
  const end = (key: string, late: boolean) => {
    const was = get();
    put({ slow: late ? [...was.slow.filter((k) => k !== key), key] : was.slow, begun: was.begun.filter(([k]) => k !== key) });
  };
  return {
    /** Whether it is known to be `slow`, or is being drawn in another tab this moment (`begun`), and so not known yet. */
    told(key: string): "slow" | "begun" | null {
      const was = get();
      if (was.slow.includes(key)) {
        // Asked for: the last to be forgotten.
        end(key, true);
        return "slow";
      }
      return !mine.has(key) && was.begun.some(([k]) => k === key) ? "begun" : null;
    },
    /** It took too long where it was drawn, and was stopped there: known as one that held the app up is. */
    mark: (key: string): void => end(key, true),
    /** `run`, timed: nothing else that holds the app up may be let run beside it. Throws `Slow` for one that took too long. */
    async during<T>(key: string, run: () => Promise<T>): Promise<T> {
      const own = { at: now(), away: resting, late: false };
      mine.set(key, own);
      if (!resting) begin(key, own.at);
      const got = await run().finally(() => {
        own.late ||= !own.away && now() - own.at > SLOW_MS;
        end(key, own.late);
        mine.delete(key);
      });
      if (own.late) throw new Slow("Too slow to be drawn");
      return got;
    },
    /**
     * The app is put away, left or reloaded (`yes`), or is back. That is what a person does when a drawing holds the app
     * up, and it is heard only once the drawing lets go, before the drawing's own end is: one that has taken too long by
     * then is slow, whatever comes after. Of any other, how long it takes is no longer told.
     */
    rest(yes: boolean): void {
      // Back from nowhere: a page says so as it first opens, too.
      if (!yes && !resting) return;
      resting = yes;
      for (const [key, own] of mine) {
        own.late ||= !own.away && now() - own.at > SLOW_MS;
        own.away = true;
        if (yes || own.late) end(key, own.late);
        else begin(key, now());
      }
    },
  };
}

/**
 * Calls on an engine all of whose calls end when one stops it. Which of them did can't be told, so each that ended that
 * way is asked once more with no other beside it: the one that stops it again is the one, and the others have their answer.
 */
export function oneByOne(stopped: (e: unknown) => boolean) {
  const calls = new Set<Promise<unknown>>();
  let line: Promise<unknown> = Promise.resolve();
  let alone = 0;
  const call = async <T>(ask: () => Promise<T>): Promise<T> => {
    const p = ask();
    calls.add(p);
    try {
      return await p;
    } finally {
      calls.delete(p);
    }
  };
  return async <T>(ask: () => Promise<T>): Promise<T> => {
    while (alone) await line;
    try {
      return await call(ask);
    } catch (e) {
      if (!stopped(e)) throw e;
      alone++;
      const again = line.then(async () => {
        await Promise.allSettled(calls);
        return call(ask);
      });
      line = again.then(
        () => void alone--,
        () => void alone--,
      );
      return again;
    }
  };
}
