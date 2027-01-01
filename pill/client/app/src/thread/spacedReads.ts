// A thread's reads of the hub that follow its calls (its files, its renders): a script that runs quick steps past those
// its entry keeps moves them at every one (`StepsPast`), and an answer is drawn unless one asked for after it was.

/** The least time between two reads that follow a thread's calls. */
export const SETTLE_GAP_MS = 1_000;
/** How long a read under way is waited for: a hub that never answers it holds back the ones after it no longer. */
export const ANSWER_MOST_MS = 10_000;

export interface SpacedReads {
  /** Reads at once, in place of a read under way and of one that waits: what `soon` asked for is in its answer. */
  now: () => void;
  /**
   * Reads once what moved can be read: at once when nothing is under way and none went this way in the last `gap`, else
   * as soon as both are so, one read for all that moved meanwhile. So steps in a burst never drop each other's answers,
   * and the last of them is always read. A read not answered in `most` is no longer waited for; its answer, if it still
   * comes, is its caller's to keep or drop.
   */
  soon: () => void;
  /** Nothing waits any more (the thread closed or is out of sight), nor for a read under way: its answer is its caller's. */
  clear: () => void;
}

/**
 * `read` asks the hub and ends, never rejecting, once its answer is kept or dropped. `late`: the read under way was not
 * answered in `most` and is let go of, said before what waited behind it is read.
 */
export function spacedReads(read: () => Promise<void>, gap = SETTLE_GAP_MS, most = ANSWER_MOST_MS, late?: () => void): SpacedReads {
  let underWay = 0;
  let count = 0;
  let owed = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let patience: ReturnType<typeof setTimeout> | undefined;
  /** Waits for no read any more. */
  const letGo = () => {
    clearTimeout(patience);
    patience = undefined;
    underWay = 0;
  };
  const now = () => {
    owed = false;
    letGo();
    const n = (underWay = ++count);
    const over = (unanswered: boolean) => {
      // A newer read went out since, or this one was let go of: nothing waits for it.
      if (n !== underWay) return;
      letGo();
      if (unanswered) late?.();
      next();
    };
    // Before the read: it may clear all as it starts.
    patience = setTimeout(() => over(true), most);
    void read().finally(() => over(false));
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
      letGo();
      clearTimeout(timer);
      timer = undefined;
    },
  };
}
