// Parts of the Terminal's screen that are about order alone: which pane's tools are whose, the question before a close,
// how long a word waits for what it names, and a read never asked for while one is out. Pure.

/** Once `work` is done, however it ends, or after `ms`, whichever is first: for what is better with it and never held up by it. */
export function doneWithin(work: Promise<unknown>, ms: number): Promise<void> {
  return new Promise((done) => {
    const end = setTimeout(done, ms);
    const over = () => (clearTimeout(end), done());
    work.then(over, over);
  });
}

/**
 * `work`, one at a time: asked for while one is `out`, that one is the answer. A read slower than what asks for it again
 * and again still lands, where the newest alone counting would throw each away.
 */
export function oneAtATime(work: () => Promise<void>) {
  let out: Promise<void> | null = null;
  return {
    get out(): Promise<void> | null {
      return out;
    },
    run: (): Promise<void> => (out ??= work().finally(() => (out = null))),
  };
}

/** What each pane lends the screen (find, paste, clear). One that leaves takes back only its own, never its successor's. */
export function createSlots<T extends object>() {
  const held: (T | null)[] = [];
  return {
    at: (i: number): T | null => held[i] ?? null,
    put(i: number, it: T, on: boolean): void {
      if (on) held[i] = it;
      else if (held[i] === it) held[i] = null;
    },
  };
}

interface Closable {
  node: string;
  id: string;
  busy: boolean;
  exited: boolean;
}

/** The question before a close: `running` false where its machine did not say whether anything runs. */
export interface CloseAsk<T> {
  t: T;
  running: boolean;
}

/**
 * Closes a terminal, asking first where a program runs in it or its machine can't say. One that looks idle is asked
 * about (`status`), so a program started a moment ago is never ended unasked. A question cancelled stays so, whatever
 * comes back later.
 */
export function createCloser<T extends Closable>(on: { status: (t: T) => Promise<T>; ask: (a: CloseAsk<T> | null) => void; close: (t: T) => void; ended: (err: unknown) => boolean }) {
  const key = (t: Closable) => `${t.node}/${t.id}`;
  const turns = new Map<string, number>();
  const next = (t: T) => (turns.set(key(t), (turns.get(key(t)) ?? 0) + 1), turns.get(key(t))!);
  let asked: CloseAsk<T> | null = null;
  const say = (a: CloseAsk<T> | null) => on.ask((asked = a));
  // One question at a time: another tab's is never put over the one being read.
  const question = (t: T, running: boolean) => {
    if (!asked || key(asked.t) === key(t)) say({ t, running });
  };
  const close = (t: T) => {
    next(t);
    on.close(t);
  };
  return {
    async want(t: T): Promise<void> {
      if (t.exited) return close(t);
      const mine = next(t);
      if (t.busy) question(t, true);
      let now: T | null = null;
      try {
        now = await on.status(t);
      } catch (err) {
        if (turns.get(key(t)) !== mine) return;
        if (on.ended(err)) return close(t);
      }
      if (turns.get(key(t)) !== mine) return;
      if (!now) return t.busy ? undefined : question(t, false);
      if (now.busy && !now.exited) question(now, true);
      else if (!t.busy) close(t);
    },
    cancel(): void {
      if (asked) next(asked.t);
      say(null);
    },
    /** Closed: its question goes with it, another tab's stays. */
    closed(t: Closable): void {
      if (asked && key(asked.t) === key(t)) say(null);
    },
    yes(): void {
      if (asked) close(asked.t);
    },
  };
}
