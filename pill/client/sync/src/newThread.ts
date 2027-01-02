// The row a thread is drawn by from the moment it is sent, before the hub has said anything of it: `thread.create`'s
// prediction (`predict.ts`), apart so that the page can draw the same row itself for the moment the worker takes to
// answer (`thread/pendingCreate.ts` in the app), with none of the rest of the predictor in its bundle.

import type { Json, Row } from "./frames.js";

/** What the row says besides what was sent. */
export interface NewThreadAt {
  member: string;
  /** Now, in UTC milliseconds. */
  now: number;
  /** The project's own discussion target, which a member's discussion that names none takes (`reduce/run.rs` `named`). */
  discussionTarget: string | null;
  /** The revision it is bumped at: past every thread held, so on top of its list. */
  bumpedRev: number;
}

/**
 * A speed (service tier) by its canonical name, as the record keeps one (`catalog::normalize_speed`): `default` is
 * `standard`, `priority` is `fast`. None for a word of no known speed (the hub refuses it).
 */
export function canonicalSpeed(raw: unknown): string | null {
  if (typeof raw !== "string") return null;
  const s = raw.trim().toLowerCase();
  return s === "default" || s === "standard" ? "standard" : s === "priority" || s === "fast" ? "fast" : s === "ultrafast" || s === "flex" ? s : null;
}

/** Whether a new thread takes its project's discussion target from the hub: a member's discussion that names no place. */
export const takesDiscussionTarget = (a: Row): boolean => typeof a.project === "string" && !!a.project && !a.target && a.anywhere !== true && !a.role && !a.parent && !a.origin;

/** The row of the thread `a` (`thread.create`'s arguments) makes, `rev` 0: the hub's own has one. */
export function newThreadRow(a: Row, at: NewThreadAt): Row {
  return {
    id: a.id as Json,
    project: a.project ?? null,
    title: a.title ?? "",
    role: a.role ?? null,
    model: a.model ?? null,
    harness: a.harness ?? null,
    chosen: Boolean(a.model || a.harness),
    // Its speed as the member picked it, canonical (the hub refuses one the model is not offered at).
    ...(a.model && canonicalSpeed(a.speed) ? { speed: canonicalSpeed(a.speed) } : {}),
    place: a.place ?? null,
    // Where it was sent to run, as the hub keeps it (`reduce/run.rs` `named`): never dropped, or the page would draw
    // the project's (a wrong "Cloud sandbox") until the hub's row comes. A member's discussion with Hive that names
    // none, and is not asked for its tasks' place (`anywhere`), takes the project's discussion target; if the hub
    // finds it cannot take this thread there, its row says so.
    target: a.target ?? (takesDiscussionTarget(a) ? at.discussionTarget || null : null),
    node: null,
    state: "asleep",
    account: null,
    origin: a.origin ?? { kind: "member", member: at.member },
    parent: a.parent ?? null,
    outcomes: a.outcomes ?? [],
    queued: [],
    context: null,
    pinned: false,
    bumped_rev: at.bumpedRev,
    snoozed_until: null,
    last_seq: 0,
    last_line: "",
    last_at: at.now,
    pinned_place: null,
    rev: 0,
    created_rev: 0,
  };
}
