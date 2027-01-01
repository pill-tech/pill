// A time limit that says how long the code takes, not how busy the machine is: for the tests that hold a walk of a
// hostile input to linear time. On a sandbox whose host was short of CPU they failed by 5% to 45%, alone too.

/** What `yardstick` takes on a machine the limits were written for. */
const YARDSTICK_MS = 250;
/** However slow the machine, a limit is never stretched past this. */
export const MOST = 4;

/** Fixed work of the kind those walks do: characters read, small arrays and strings made. */
function yardstick() {
  let n = 0;
  for (let k = 0; k < 20; k++) {
    const text = `a "${k}" b\n`.repeat(100_000);
    const at = [];
    for (let i = 0; i < text.length; i++) if (text[i] === "\n" || text[i] === " ") at.push(i);
    n += at.length + text.split("\n").map((line) => line.trim() + k).join("").length;
  }
  return n;
}

/** What `inTime` throws for a `run` past its limit; anything else it throws is `run`'s own. */
export class TooSlow extends Error {}

const timed = (run, clock) => {
  const from = clock();
  run();
  return clock() - from;
};

/**
 * `run` takes under `limit` ms, the fastest of three goes, or throws. A go past it is read against the yardstick, timed
 * right after: on a machine that takes twice as long over that, twice the limit, and `MOST` times at the very most, so
 * what is quadratic on inputs this long still fails. A pass that needed it is said. Its own assertions throw as they are.
 */
export function inTime(limit, run, what = "it", { clock = () => performance.now(), stick = yardstick, say = console.log } = {}) {
  const said = [];
  for (let go = 0; go < 3; go++) {
    const ms = timed(run, clock);
    if (ms < limit) return;
    const slow = Math.min(MOST, Math.max(1, timed(stick, clock) / YARDSTICK_MS));
    if (ms < limit * slow) return void say(`inTime: ${what} took ${Math.round(ms)} ms, past its ${limit} ms limit: passed, the machine being ${slow.toFixed(1)}x slow`);
    said.push(`${Math.round(ms)} ms (the machine ${slow.toFixed(1)}x slow)`);
  }
  throw new TooSlow(`${what} took ${said.join(", ")}; the limit is ${limit} ms`);
}
