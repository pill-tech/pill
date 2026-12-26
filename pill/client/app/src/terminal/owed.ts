// Terminals closed here while their machine was away: off the screen for good, and still to be closed there. Asked again
// on a clock of its own while any is left, whatever screen is open: a shell left running keeps its sandbox awake, and
// nothing on screen would say so. Forgotten with the page (such a shell is then listed, a tab again). Pure: the close
// and the clock are passed in.

import { NOT_FOUND, isAway, reasonOf } from "./reasons";

export interface OwedTerminal {
  node: string;
  id: string;
}

/** How long before the first ask again, the most between two, and how long a machine that never comes back is asked for. */
export const OWED_FIRST_MS = 15_000;
export const OWED_MOST_MS = 60_000;
export const OWED_FOR_MS = 12 * 3_600_000;

export interface OwedOptions {
  close: (t: OwedTerminal) => Promise<unknown>;
  /** Told once it is closed there: a list asked for before then may still name it. */
  closed?: (t: OwedTerminal) => void;
  now?: () => number;
  /** Runs `fn` once, `ms` from now; answers its undo. */
  later?: (fn: () => void, ms: number) => () => void;
}

export function createOwed({ close, closed, now = Date.now, later = (fn, ms) => ((t) => () => clearTimeout(t))(setTimeout(fn, ms)) }: OwedOptions) {
  const owed = new Map<string, { t: OwedTerminal; until: number; asking: boolean }>();
  const keyOf = (t: OwedTerminal) => `${t.node}/${t.id}`;
  let undo: (() => void) | null = null;
  let wait = OWED_FIRST_MS;
  /** Owed no more; with nothing left, the clock stops. */
  const settle = (key: string) => {
    owed.delete(key);
    if (owed.size === 0) (undo?.(), (undo = null));
  };

  const ask = async (key: string) => {
    const o = owed.get(key);
    if (!o || o.asking) return;
    if (now() >= o.until) return settle(key);
    o.asking = true;
    try {
      await close(o.t);
      settle(key);
      closed?.(o.t);
    } catch (err) {
      // Closed there already, or refused for good: nothing is owed. Away still, it is asked again.
      const reason = reasonOf(err);
      if (isAway(reason)) return void (o.asking = false);
      settle(key);
      if (reason.includes(NOT_FOUND)) closed?.(o.t);
    }
  };
  const all = () => Promise.all([...owed.keys()].map(ask));
  const next = () => {
    if (undo || owed.size === 0) return;
    undo = later(() => {
      undo = null;
      wait = Math.min(OWED_MOST_MS, wait * 2);
      void all().then(next);
    }, wait);
  };

  return {
    has: (t: OwedTerminal): boolean => owed.has(keyOf(t)),
    size: (): number => owed.size,
    add(t: OwedTerminal): void {
      owed.set(keyOf(t), { t: { node: t.node, id: t.id }, until: now() + OWED_FOR_MS, asking: false });
      // Sooner again for one just closed.
      wait = OWED_FIRST_MS;
      undo?.();
      undo = null;
      next();
    },
    /** It is there now (a list named it): closed at once. */
    back: (t: OwedTerminal): Promise<void> => ask(keyOf(t)),
    /** Closed, by whichever way: nothing is owed. */
    done: (t: OwedTerminal): void => settle(keyOf(t)),
  };
}
