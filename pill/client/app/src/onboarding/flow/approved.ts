// What comes after the other device said yes: its sign-in held until this device is that one, and a browser moved from the
// Pill it is on to that device's. With no page and no hub of its own, so the tests run it as it is.

/**
 * A sign-in the other device approved, until it is kept and opened (`open`: null once it is, else why not). A screen left
 * before that starts lets go of it (`drop`: signed out where it was made). Once it has started, how it ends decides, not
 * the screen: opened, it is this device's and never let go of; not opened, with the screen gone, it is.
 */
export function approval<T, Why>(on: { open: (got: T) => Promise<Why | null>; drop: (got: T) => void; failed: (why: Why) => void; broke: Why }): { hold: (got: T) => void; open: () => Promise<void>; leave: () => void } {
  let got: T | null = null;
  let opening = false;
  let gone = false;
  const drop = () => {
    const was = got;
    got = null;
    if (was !== null) on.drop(was);
  };
  return {
    hold: (it) => void (got = it),
    async open() {
      if (got === null || opening || gone) return;
      opening = true;
      let why: Why | null;
      try {
        why = await on.open(got);
      } catch {
        why = on.broke;
      }
      opening = false;
      if (why === null) got = null;
      else if (gone) drop();
      else on.failed(why);
    },
    leave() {
      gone = true;
      if (!opening) drop();
    },
  };
}

/** How long a browser waits for the hub here to say it is signed out, before it stays where it is. */
export const LEFT_MS = 10_000;
/** How long a sign-in nobody takes is waited for as it is signed out where it was made. */
const DROP_MS = 3_000;

const after = <T>(ms: number, value: T): { done: Promise<T>; clear: () => void } => {
  let t: ReturnType<typeof setTimeout> | undefined;
  return { done: new Promise<T>((r) => (t = setTimeout(() => r(value), ms))), clear: () => clearTimeout(t) };
};

/**
 * Whether the hub here signed this browser out, by its `answer` to the revoke or by ending the line (`signedOut`). The
 * hub's no is one at once; but where the line ended before its yes came, this device's own engine gives the command up
 * as `signed_out`, which is that yes. An answer lost is the line's end to say, waited for up to `ms`.
 */
export async function leftIt(answer: Promise<{ ok: boolean; rejected?: { why?: unknown } }>, signedOut: () => boolean, ms = LEFT_MS): Promise<boolean> {
  let over = false;
  const said = answer.then((a) => a.ok === true || a.rejected?.why === "signed_out" || signedOut(), () => null);
  const ended = (async () => {
    while (!over && !signedOut()) await new Promise((r) => setTimeout(r, 100));
    return true;
  })();
  const late = after(ms, false);
  try {
    return (await Promise.race([said, ended, late.done])) ?? (await Promise.race([ended, late.done]));
  } finally {
    over = true;
    late.clear();
  }
}

/**
 * This browser is signed out of the Pill it was on: `got` kept, and the page opened again on it. Where another tab signed
 * it in elsewhere meanwhile (`another`), that one stays: `got` is let go of, and the page opens on that tab's.
 */
export async function moveTo<T>(got: T, another: boolean, on: { hold: (got: T) => void; drop: (got: T) => Promise<unknown>; reload: () => void }, ms = DROP_MS): Promise<void> {
  if (another) {
    const late = after(ms, false);
    await Promise.race([on.drop(got).catch(() => false), late.done]);
    late.clear();
  } else on.hold(got);
  on.reload();
}
