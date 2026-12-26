// How a setup sheet ends (SetupSheet.tsx), kept apart from the sheet so it is driven in a test with no page: whether
// closing it (Cancel, ×) or taking it down with its screen hands on what it made (`onDone`) or calls it off and takes
// back what it made (`callOff`, then `rollBack`), and the owner's "Other machines and sandboxes" off, written as the
// last step of a sign-in (`finishOthers`).
//
// An off still on its way, or one that did not save, leaves the sheet not finished (P2-B, Review 2 #27571; Review 2b
// #28351): Cancel, or the screen going away, then takes back the connection and profile it made, never leaving them
// open to other machines by default. Try again finishes it once the write holds. A try stopped with the sheet left open
// ("Stop waiting", "Back") is the same: its late answer never finishes the sheet (#54904).

/** A write's answer, as the hub's: done, or refused with its reason. */
export type Wrote = { ok: true } | { ok: false; reason: string };

/** Where a sheet stands at its end: closed (by any way), and finished (its sign-in answered and every write held). */
export interface SheetEnd<M> {
  readonly closed: boolean;
  readonly finished: boolean;
  /** The sign-in answered and the owner's word held (`finishOthers`). Nothing once closed: what was called off stays so. */
  finishing(): void;
  /** The sheet went back to a stage before its last (a stop, a new try): what is made from here on is taken back again. */
  reopen(): void;
  /** Cancel or ×: finished, what it made is handed on; else it is called off. False where it was closed already. */
  close(made: M | null): boolean;
  /** The screen that drew it went away while it was open: as `close`. False where it was closed already. */
  cleanup(made: M | null): boolean;
  /** Done from inside (its last step, or a sign-in again): closed, with nothing more to hand on. */
  done(): void;
}

/** A sheet's end: `onDone` hands on what it made, `callOff` ends what it began and takes back what it made. */
export function sheetEnd<M>(deps: { onDone: (made: M) => void; callOff: () => void }): SheetEnd<M> {
  let closed = false;
  let finished = false;
  const end = (made: M | null): boolean => {
    if (closed) return false;
    if (finished && made) deps.onDone(made);
    if (!finished) deps.callOff();
    closed = true;
    return true;
  };
  return {
    get closed() {
      return closed;
    },
    get finished() {
      return finished;
    },
    finishing: () => {
      if (!closed) finished = true;
    },
    reopen: () => {
      if (!closed) finished = false;
    },
    close: end,
    cleanup: end,
    done: () => void (closed = true),
  };
}

/**
 * The owner's word on other machines, written where it was offered and flipped from what the connection holds: left
 * as it was, nothing is written (a new connection is open to other machines by default).
 */
export async function saveOthers(o: {
  connection: string | undefined;
  offered: boolean;
  pick: boolean | null;
  /** What the connection holds now: on unless it says false. */
  now: boolean;
  update: (a: { connection: string; proxy_allowed: boolean }) => Promise<{ ok: boolean; reason?: string }>;
}): Promise<Wrote> {
  if (!o.connection || !o.offered || o.pick === null || o.pick === o.now) return { ok: true };
  const w = await o.update({ connection: o.connection, proxy_allowed: o.pick });
  return w.ok ? { ok: true } : { ok: false, reason: w.reason ?? "" };
}

/**
 * `finish`'s first step: finished only once the owner's word is saved. A close while it is on its way, or after it did
 * not save, takes it all back; the caller goes no further where its try is over (`live`: the sheet closed, or the try
 * was stopped and its rows taken back), and that try finishes nothing.
 */
export async function finishOthers<M>(end: SheetEnd<M>, o: Parameters<typeof saveOthers>[0], live: () => boolean): Promise<Wrote> {
  const w = await saveOthers(o);
  if (w.ok && live()) end.finishing();
  return w;
}

/** Takes back what a sheet made: its profile, then its connection where no other profile is on it. */
export async function rollBack(o: { profile: string; connection: string; others: () => boolean; removeProfile: (profile: string) => Promise<unknown>; disconnect: (connection: string) => Promise<unknown> }): Promise<void> {
  if (o.profile) await o.removeProfile(o.profile);
  if (o.connection && !o.others()) await o.disconnect(o.connection);
}

/**
 * What a failed first check says where its reason is not plain words (a 401's JSON, a docs link): after a login that
 * finished, never the login's own refusal ("GitHub turned the request down.") the vendor never gave (#45188); else the
 * flow's failure sentence, `fail`, as before.
 */
export function testFailWords(o: { step?: "login" | "probe"; name: string; fail: string }): string {
  return o.step === "login" ? checkFailedAfterSignIn(o.name) : o.fail;
}

/** A sign-in that finished, then its first check failed: said as such, by any way it signed in (a device code, the hub's). */
export const checkFailedAfterSignIn = (name: string): string => `Signed in, but ${name}'s check did not pass. Try again.`;
