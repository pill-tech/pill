// One place's access to one integration, written to one change at a time: a grant, and an Undo of one. Each waits for the
// one before it, and for the copy to show what that one wrote, so what a grant's Undo puts back is never read from before
// another grant to the same place. And what an Undo takes back: what its own grant gave, never what was given since.

import { LEVELS } from "./types";
import type { AccessDecision, AccessPolicyRow, Level } from "./types";

/** Tells the copy's revision each time its rows are told: `the().onRows` (`@pill/sync`). */
export type RowsTold = (fn: (rev: number) => void) => () => void;

/** The longest a change waits for the rows of the one before it: past it, it goes on with those there are. */
export const ROWS_WAIT_MS = 5_000;

/**
 * Follows the copy's rows from now, before a write is sent. Given the revision the write was taken at, resolves once the
 * page shows its rows: they may have come before the answer, or come after it. None (refused): at once.
 */
export function followRows(told: RowsTold): (rev: number | undefined) => Promise<void> {
  let at = -1;
  let hear: (() => void) | null = null;
  const off = told((rev) => {
    at = Math.max(at, rev);
    hear?.();
  });
  return (rev) =>
    new Promise((done) => {
      const end = () => {
        clearTimeout(late);
        hear = null;
        off();
        done();
      };
      const late = setTimeout(end, ROWS_WAIT_MS);
      if (rev === undefined || at >= rev) return end();
      hear = () => void (at >= rev && end());
    });
}

/** The last write of each lane, and what the next waits for after it. */
const lanes = new Map<string, Promise<unknown>>();

/**
 * Runs `run` once every write before it in the lane has ended and its rows are here. `until`: what the next one waits for
 * past this one's own answer, which is given at once.
 */
export function inLane<T>(key: string, run: (until: (rows: Promise<unknown>) => void) => Promise<T>): Promise<T> {
  let rows: Promise<unknown> = Promise.resolve();
  const mine = (lanes.get(key) ?? Promise.resolve()).then(() => run((p) => (rows = p)));
  const over = mine.then(
    () => rows,
    () => undefined,
  ).catch(() => undefined);
  lanes.set(key, over);
  void over.then(() => void (lanes.get(key) === over && lanes.delete(key)));
  return mine;
}

/**
 * Whether an answer can be taken back: never a Deny (the request stays answered), a grant only when what the place had was
 * read before it (M7), and none that turned other machines on with it, which no Undo turns off again.
 */
export const grantUndoable = (d: AccessDecision, known: boolean, enable: boolean): boolean => !enable && (d === "allow_once" || (d === "grant_to_project" && known));

const lower = (a: Level = "standard", b: Level = "standard"): Level => (LEVELS.indexOf(a) <= LEVELS.indexOf(b) ? a : b);

/**
 * The place's access with one grant taken back: `now`, but for what the request asked (its profile, or the whole
 * integration), which is as it was before (`was`). It only ever lowers: what has been taken away or lowered since, in
 * Settings or by another request's Undo, stays so.
 */
export function policyWithout(request: { profile?: string | null }, was: AccessPolicyRow | undefined, now: AccessPolicyRow | undefined): AccessPolicyRow | undefined {
  if (!now) return undefined;
  if (!request.profile) {
    if (!now.all_profiles) return now;
    return was?.all_profiles ? { ...now, max_capability_tier: lower(was.max_capability_tier, now.max_capability_tier) } : { ...now, all_profiles: false, max_capability_tier: was?.max_capability_tier };
  }
  const had = was?.profiles?.find((g) => g.profile === request.profile);
  return {
    ...now,
    profiles: (now.profiles ?? []).flatMap((g) => (g.profile !== request.profile ? [g] : had ? [{ ...g, max_capability_tier: lower(had.max_capability_tier, g.max_capability_tier) }] : [])),
  };
}
