// One thing's writes from every row of every page that sets it (a place: its Work rows, its At once, its On, its
// Access), held in one lane: one write at a time, in the order made, and each sent against the device's copy of the row
// (`expect`) only once that copy holds every write that held before it (#20397, Review 1 P2-2).
//
// The hub answers a write before its row reaches the device (the answer comes straight back; the row through the
// fan-out), and a row is written at its write's own revision (`Done.rev`). So a lane keeps the highest revision a
// write of its own was applied at: while the device's copy is below it, that copy is behind only by the lane's own
// writes, and the next goes without `expect` rather than be refused by its own page ("Changed elsewhere"). Once the
// copy reaches it, `expect` comes back, so a change made elsewhere since is still refused. A whole value written at
// once (a reach, which `reach.set` replaces) is built on the last one that held until the row reaches that revision,
// never on the row as it was, so a later change never undoes the one before it.
//
// A lane's marks are one session's (#23132 N3): another hub, a sign-out, or a copy whose settled revision went back (a
// hub restored, the copy caught up from it) starts a new one (`resetWriteLanes`), so `expect` is never skipped against
// revisions the hub no longer counts from. A routine catch-up on the same hub starts none (#23779 Minor 4).
//
// Pure: no page, no signals. Places.tsx, Reach.tsx and Form.tsx (HeldCount) hold the hooks round it; sync.ts says when
// a session starts. A new session clears what screens read of the last hub as well (`shell/hubSwitch.ts`, a leaf).

import { hubSwitched } from "../shell/hubSwitch";

/** A thing's lane: the writes still out (each starts when the one before has answered) and its highest applied rev. */
interface Lane {
  tail: Promise<unknown>;
  applied: number;
}

const lanes = new Map<string, Lane>();

/** The session the lanes' marks belong to: a write's answer, or a value held, from an earlier one counts for nothing. */
let session = 0;

function laneOf(key: string): Lane {
  let lane = lanes.get(key);
  if (!lane) lanes.set(key, (lane = { tail: Promise.resolve(), applied: 0 }));
  return lane;
}

/** The lane of a place, shared by everything that writes the place row (`place.update`, and `reach.set` on it). */
export const placeLane = (place: string) => `place:${place}`;

/**
 * A new session (another hub, or the copy's revision gone back): every lane's applied mark and every value held by a
 * writer is forgotten, so the next write goes against the row (`expect`) again. The writes still out keep their order
 * (the lanes' tails are kept), and one out across the reset marks nothing when it answers. `wentBack`: the same hub's
 * copy gone back (`SessionWatch`), as `onHubSwitch` passes on.
 */
export function resetWriteLanes(wentBack = false): void {
  session++;
  for (const lane of lanes.values()) lane.applied = 0;
  // What one screen read of the hub (Inbox History's filters, its past notices and requests) goes on the same edges.
  hubSwitched(wentBack);
}

/** A line's status as a session watch reads it (`@pill/sync`'s `Status`, in part). */
export interface SessionStatus {
  rev?: number;
  hubKey?: string | null;
  signedOut?: string;
  caughtUp?: boolean;
  sync?: { phase?: string } | null;
}

/**
 * Whether a status's revision is the copy's settled one: caught up, and no catch-up going (`sync.phase` "ready"). A
 * catch-up that sends a collection whole zeroes its revision while it streams (`have`, so `rev`, is 0 until it ends),
 * and a catch-up again on a line already caught up (`behind`) keeps `caughtUp` while it does: neither is a copy gone
 * back. A status that says no phase is read by `caughtUp` alone.
 */
const settled = (s: SessionStatus) => s.caughtUp === true && (!s.sync || s.sync.phase === "ready");

/** A line's watch: whether a status starts a new session, and whether the last one that did is the same hub's copy gone back. */
export interface SessionWatch {
  (s: SessionStatus): boolean;
  wentBack(): boolean;
}

/**
 * Watches the line's status for a new session: true when the hub is another (its key), the device was signed out, or
 * the copy's settled revision went back (a hub restored, caught up from it). Only settled revisions are compared, so a
 * routine catch-up on the same hub, whose whole collections read 0 until it ends at or past where it was, starts none.
 * Each line's status goes through one watch, made when the line starts.
 */
export function sessionWatch(): SessionWatch {
  let hub: string | null = null;
  let rev = 0;
  let out = false;
  let back = false;
  const watch = (s: SessionStatus) => {
    const key = s.hubKey || null;
    const at = Number(s.rev) || 0;
    const gone = !!s.signedOut;
    const still = settled(s);
    const moved = hub !== null && key !== null && key !== hub;
    const fresh = moved || (still && at < rev) || (gone && !out);
    if (key !== null) hub = key;
    // Another hub counts its revisions from its own start: the last hub's is forgotten, so its first settled revision,
    // below where the last one was, never starts a second session (#24080 n3).
    if (moved) rev = 0;
    if (still) rev = at;
    out = gone;
    if (fresh) back = !moved && !gone;
    return fresh;
  };
  return Object.assign(watch, { wentBack: () => back });
}

/**
 * A count's steps, sent one after another (`HeldCount`, #23779 Minor 3): every value stepped since none was out, kept
 * until the last of them has answered. While one is out, a saved value that is one of them is a step's own echo (or a
 * page that read again before its write answered, Sandboxes') and the latest stepped stays shown; any other is a
 * change made elsewhere, shown at once. Kept as a set of the values sent, never taken out one by one as each answers:
 * a place's echo comes after its answer, so step 2's echo while step 3 is out is still a step's, and 2 -> 3 -> 2 keeps
 * the 2 sent last.
 */
export function heldSteps() {
  let out = 0;
  const sent = new Set<number>();
  return {
    /** A step of `n` sent. */
    sent(n: number): void {
      out++;
      sent.add(n);
    },
    /** A step answered (held or not): once none is out, the values sent are forgotten. */
    answered(): void {
      out = Math.max(0, out - 1);
      if (!out) sent.clear();
    },
    /**
     * Whether a saved value read again (`saved`, read last as `was`) keeps what is shown: it did not move, or a step
     * holds it (a step is out and `saved` is one sent). "Did not move" is `Object.is`, so a count saved as no number
     * (NaN) read again is no change, and never takes a step still out off the row (#24080 m2).
     */
    keeps(saved: number, was: number | undefined): boolean {
      return Object.is(saved, was) || (out > 0 && sent.has(saved));
    },
  };
}

/** Runs `write` once every write before it in `key`'s lane has answered; its answer is `write`'s. */
export function inLane<T>(key: string, write: () => Promise<T>): Promise<T> {
  const lane = laneOf(key);
  const run = lane.tail.then(write);
  lane.tail = run.catch(() => undefined);
  return run;
}

/** A write in `key`'s lane held, applied by the hub at `rev` (its answer's): the device's copy is behind until it gets there. */
export function heldAt(key: string, rev: number): void {
  const lane = laneOf(key);
  if (Number.isFinite(rev) && rev > lane.applied) lane.applied = rev;
}

/** Whether the device's copy of `key`'s row, at `rev`, holds every write of the lane that held: only then is one sent against it. */
export function caughtUp(key: string, rev: number): boolean {
  return rev >= laneOf(key).applied;
}

/** What a write answers in a lane: whether it held, and the revision the hub applied it at (0 when not said). */
export interface Held {
  ok: boolean;
  rev: number;
}

/** A row as a lane reads it: its id, its revision, and the rest of it. */
export type LaneRow = { id?: unknown; rev?: unknown } & Record<string, unknown>;

const revOf = (row: LaneRow) => Number(row.rev ?? 0) || 0;

/**
 * A change to a row, in its lane: `change` read from the row as the device holds it when the change goes (null sends
 * nothing), sent by `act` against that row (`against`) only when the row has caught up with the lane. Answers `act`'s
 * answer, or null when nothing was sent. `onHeld` is told the revision a write that held was applied at, inside the
 * lane (before the next write in it reads the row), unless a new session began while it was out.
 */
export function writeRow<R extends LaneRow>(
  key: string,
  row: () => R,
  change: Record<string, unknown> | ((row: R) => Record<string, unknown> | null),
  act: (change: Record<string, unknown>, against: R | undefined) => Promise<Held>,
  onHeld?: (rev: number) => void,
): Promise<Held | null> {
  return inLane(key, async () => {
    const now = row();
    const said = typeof change === "function" ? change(now) : change;
    if (!said) return null;
    const was = session;
    const out = await act(said, caughtUp(key, revOf(now)) ? now : undefined);
    if (out.ok && was === session) {
      heldAt(key, out.rev);
      onHeld?.(out.rev);
    }
    return out;
  });
}

/**
 * A value written whole (a reach: `reach.set` replaces it), in its lane: each change is built on `now()`, the last
 * value of this writer that held until the row reaches the revision it was applied at, else the row's own.
 */
export function wholeWriter<V>(key: string, rev: () => number, value: () => V) {
  let mine: { applied: number; value: V; session: number } | null = null;
  const now = (): V => (mine && mine.session === session && rev() < mine.applied ? mine.value : value());
  return {
    now,
    /** `next` (or built on `now()` as it is when it goes), sent by `send`; answers `send`'s own answer. */
    write<T>(next: V | ((from: V) => V), send: (v: V) => Promise<Held & { out: T }>): Promise<T> {
      return inLane(key, async () => {
        const v = typeof next === "function" ? (next as (from: V) => V)(now()) : next;
        const was = session;
        const got = await send(v);
        if (got.ok && got.rev && was === session) {
          mine = { applied: got.rev, value: v, session };
          heldAt(key, got.rev);
        }
        return got.out;
      });
    },
  };
}

/**
 * A value this writer sent, read in its stead until the row reaches the revision it was applied at (a When full just
 * chosen, which a wait stepped after it is read against).
 */
export function sentValue<V>() {
  let mine: { applied: number; value: V; session: number } | null = null;
  return {
    /** The value to read: this writer's own while the row (at `rev`) is behind it, else the row's (`row`). */
    read: (rev: number, row: V): V => (mine && mine.session === session && rev < mine.applied ? mine.value : row),
    /** A write of `value` held at `applied` (0: unknown, so nothing is held). */
    held: (applied: number, value: V) => void (mine = applied ? { applied, value, session } : null),
  };
}

/**
 * A press that sends once until it has answered (a question's yes, #23132 N2): a second press while the first still
 * waits in its lane, or is out, sends nothing and answers null. `busy` is told when one goes out and when it answers.
 */
export function oncePending<T>(run: () => Promise<T>, busy?: (out: boolean) => void): () => Promise<T> | null {
  let out = false;
  return () => {
    if (out) return null;
    out = true;
    busy?.(true);
    let ran: Promise<T>;
    try {
      ran = run();
    } catch (e) {
      ran = Promise.reject(e);
    }
    return ran.finally(() => {
      out = false;
      busy?.(false);
    });
  };
}

/** For tests: every lane forgotten. */
export function resetLanes(): void {
  lanes.clear();
}
