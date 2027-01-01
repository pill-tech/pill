// A thread's reads of the hub that follow its calls (its files, its renders): a script that runs quick steps past those
// its entry keeps moves them at every one (`StepsPast`), and each read drops the answer of the one before it.

/** The least time between two reads that follow a thread's calls. */
export const SETTLE_GAP_MS = 1_000;

export interface SpacedReads {
  /** Reads at once, in place of a read under way and of one that waits: what `soon` asked for is in its answer. */
  now: () => void;
  /**
   * Reads once what moved can be read: at once when nothing is under way and none went this way in the last `gap`, else
   * as soon as both are so, one read for all that moved meanwhile. So steps in a burst never drop each other's answers,
   * and the last of them is always read.
   */
  soon: () => void;
  /** Nothing waits any more (the thread closed or is out of sight). A read under way is left to its caller. */
  clear: () => void;
}

/** `read` asks the hub and ends, never rejecting, once its answer is kept or dropped. */
export function spacedReads(read: () => Promise<void>, gap = SETTLE_GAP_MS): SpacedReads {
  let underWay = 0;
  let count = 0;
  let owed = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const now = () => {
    owed = false;
    const n = (underWay = ++count);
    void read().finally(() => {
      // A newer read went out since: that one is waited for.
      if (n !== underWay) return;
      underWay = 0;
      next();
    });
  };
  const next = () => {
    if (!owed || underWay || timer !== undefined) return;
    timer = setTimeout(() => {
      timer = undefined;
      next();
    }, gap);
    now();
  };
  return {
    now,
    soon: () => {
      owed = true;
      next();
    },
    clear: () => {
      owed = false;
      clearTimeout(timer);
      timer = undefined;
    },
  };
}
