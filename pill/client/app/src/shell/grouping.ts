// The sidebar's groups of threads (in play, working, waiting, snoozed, settled), told apart from a list
// snapshot of each thread's state and snooze: the pure part of `settle.tsx`.

import type { MemberUiPrefs, Row } from "@pill/sync";

/** Whether a thread is snoozed now: a time to wake that has not come yet. */
export function snoozedUntil(t: Row | null | undefined, at: number): number | null {
  const until = Number(t?.snoozed_until ?? 0);
  return until > at ? until : null;
}

/** Splits keys in list order into in play, snoozed (soonest first) and settled; `keep` leaves out those it refuses. */
export function groupThreads(keys: string[], picked: Record<string, Row>, at: number, away?: Set<string>, keep?: (t: Row, key: string) => boolean): { active: string[]; snoozed: Array<{ key: string; until: number }>; settled: string[] } {
  const active: string[] = [];
  const snoozed: Array<{ key: string; until: number }> = [];
  const settled: string[] = [];
  for (const k of keys) {
    if (away?.has(k)) continue;
    const t = picked[k];
    if (!t || (keep && !keep(t, k))) continue;
    const until = snoozedUntil(t, at);
    if (t.state === "archived") settled.push(k);
    else if (until) snoozed.push({ key: k, until });
    else active.push(k);
  }
  snoozed.sort((a, b) => a.until - b.until);
  return { active, snoozed, settled };
}

/** What a thread row's mark says: the thread's status as the hub reads it (`ThreadStatus`), the quiet ones left out. */
export type Mark = "needs" | "stuck" | "failed" | "queued" | "running" | "updating" | null;

/** A turn of it runs now: a turn waiting in the queue for a slot does not. */
export function runsNow(t: Row): boolean {
  return t.state === "running" || (!!t.turn && t.state !== "queued");
}

/**
 * In the hub's order: needs you, stuck (a quiet turn judged so), waiting in the queue for a slot, running (or, running
 * still, its cloud sandbox being updated before the turn reaches it), then the last turn failed.
 */
export function threadMark(t: Row, needs: Set<string>): Mark {
  if (needs.has(String(t.id ?? ""))) return "needs";
  if (t.quiet && (t.quiet as Row).stuck_at) return "stuck";
  if (t.state === "queued") return "queued";
  if (runsNow(t)) return t.sandbox_status === "updating" ? "updating" : "running";
  const last = t.last_turn as Row | null | undefined;
  if (last && last.how === "failed") return "failed";
  return null;
}

/**
 * Judged stuck: a quiet turn the hub marked so (`quiet.stuck_at`). Read from a list snapshot (`usePicks`, the dotted
 * path its key) or from a whole row.
 */
export function isStuck(t: Row): boolean {
  return Boolean(t["quiet.stuck_at"] || (t.quiet as Row | null | undefined)?.stuck_at);
}

/**
 * Keys in list order split into the rest and those working: a turn of it runs now (`runsNow`) and it is not pinned. A
 * pinned thread stays at the top of its list while it works; one waiting in the queue for a slot is not working yet.
 * Nor is one judged stuck, nor one `keep` names (those that need the member, hold a draft or are being renamed): what
 * waits on the member stays in the list.
 */
export function splitWorking(keys: string[], picked: Record<string, Row>, keep?: ReadonlySet<string>): { rest: string[]; working: string[] } {
  const rest: string[] = [];
  const working: string[] = [];
  for (const k of keys) {
    const t = picked[k];
    (t && t.pinned !== true && runsNow(t) && !isStuck(t) && !keep?.has(k) ? working : rest).push(k);
  }
  return { rest, working };
}

/**
 * Waits in the background on a thread, a tool or a task: its harness holds background work (`holds_work`: commands,
 * tool calls or agents of its own left running), it waits on helpers it handed work to (`waits_on_helpers`) or on its
 * helpers with no end (`helper_wait_indefinite`), a queued or running job will wake it when it ends (`jobThreads`: the
 * job's `notify_thread`, the thread its end wakes), or a wake is set for it (`wakeThreads`). A peer's answer is never
 * waited on at rest: a turn waits for it while it runs. Read from a list snapshot (`usePicks`) or a whole row.
 */
export function isWaiting(t: Row, id: string, jobThreads?: ReadonlySet<string>, wakeThreads?: ReadonlySet<string>): boolean {
  return (
    t.holds_work === true ||
    (Array.isArray(t.waits_on_helpers) && t.waits_on_helpers.length > 0) ||
    t.helper_wait_indefinite === true ||
    Boolean(jobThreads?.has(id)) ||
    Boolean(wakeThreads?.has(id))
  );
}

/**
 * Keys in list order split into the rest and those waiting in the background (`isWaiting`), for the Waiting fold. A
 * thread whose turn runs now is working, never waiting (it stays in Working, or in the list with Working off), nor is
 * one queued for a slot. As with Working, a pinned thread stays at the top of its list, and one judged stuck or named in
 * `keep` (needs the member, holds a draft, is being renamed) stays in the list: what is ready for the member stays.
 */
export function splitWaiting(
  keys: string[],
  picked: Record<string, Row>,
  keep?: ReadonlySet<string>,
  jobThreads?: ReadonlySet<string>,
  wakeThreads?: ReadonlySet<string>,
): { rest: string[]; waiting: string[] } {
  const rest: string[] = [];
  const waiting: string[] = [];
  for (const k of keys) {
    const t = picked[k];
    (t && t.pinned !== true && t.state !== "queued" && !runsNow(t) && !isStuck(t) && !keep?.has(k) && isWaiting(t, k, jobThreads, wakeThreads) ? waiting : rest).push(k);
  }
  return { rest, waiting };
}

/**
 * The threads a queued or running job will wake when it ends: its `notify_thread` (the thread its end wakes, which may
 * not be the one it runs for: a Hive's job on a thread under it, or one a member let a helper run), else its `thread`
 * on a row from before `notify_thread`. Read from the jobs' list snapshots (`usePicks`).
 */
export function jobWaiters(jobs: Iterable<Row>): Set<string> {
  const out = new Set<string>();
  for (const job of jobs) {
    const woken = typeof job.notify_thread === "string" ? job.notify_thread : typeof job.thread === "string" ? job.thread : null;
    if (woken) out.add(woken);
  }
  return out;
}

/** A thread list's rows in play, split for the sidebar: the list itself, its Working fold and its Waiting fold. */
export interface SidebarSplit {
  rest: string[];
  working: string[];
  waiting: string[];
}

/**
 * The rows in play split into the list, Working (when shown) and then Waiting (when shown) from what is left. `stay`
 * names the rows that stay in the list whatever they do (they need the member, or hold a draft). The row being renamed
 * (`editing`) never leaves for a fold mid-rename, where it would go undrawn: renamed in the list, it stays there; renamed
 * in Working or Waiting, it stays in that fold while it still belongs there, and goes to the list (which always draws it)
 * rather than into the other fold, closed and new. `prev` is the split before this one.
 */
export function splitSidebarThreads(
  active: string[],
  picked: Record<string, Row>,
  on: { working: boolean; waiting: boolean },
  stay: ReadonlySet<string>,
  editing: string | null,
  prev?: SidebarSplit,
  jobThreads?: ReadonlySet<string>,
  wakeThreads?: ReadonlySet<string>,
): SidebarSplit {
  const inWorking = !!editing && !!prev?.working.includes(editing);
  const inWaiting = !!editing && !!prev?.waiting.includes(editing);
  const keep = new Set(stay);
  if (editing && !inWorking && !inWaiting) keep.add(editing);
  const workingKeep = editing && inWaiting ? new Set([...keep, editing]) : keep;
  const waitingKeep = editing && inWorking ? new Set([...keep, editing]) : keep;
  const w = on.working ? splitWorking(active, picked, workingKeep) : { rest: active, working: [] };
  const v = on.waiting ? splitWaiting(w.rest, picked, waitingKeep, jobThreads, wakeThreads) : { rest: w.rest, waiting: [] };
  return { rest: v.rest, working: w.working, waiting: v.waiting };
}

/** Which of a thread list's folds the member shows (Settings, General, Sidebar sections). */
export interface SidebarSections {
  /** Working: on at first. */
  working: boolean;
  /** Waiting: off at first. */
  waiting: boolean;
  /** Snoozed hidden: off at first. */
  hideSnoozed: boolean;
}

/** The three section switches as the resolved preferences say them. */
export type SectionPrefs = Pick<MemberUiPrefs, "showWaitingSection" | "hideWorkingSection" | "hideSnoozedThreads">;

/**
 * The section switches: from the resolved preferences when given (with a change drawn ahead of the hub's answer), else
 * from the member row's `ui_prefs`. Only `true` turns a switch on; anything else is off, so Working and Snoozed show and
 * Waiting does not.
 */
export function sidebarSections(member: Row | null | undefined, resolved?: SectionPrefs | null): SidebarSections {
  if (resolved) return { working: resolved.hideWorkingSection !== true, waiting: resolved.showWaitingSection === true, hideSnoozed: resolved.hideSnoozedThreads === true };
  const wire = member?.ui_prefs;
  const on = (field: string) => !!wire && typeof wire === "object" && !Array.isArray(wire) && (wire as Record<string, unknown>)[field] === true;
  return { working: !on("hide_working_section"), waiting: on("show_waiting_section"), hideSnoozed: on("hide_snoozed_threads") };
}

// ------------------------------------------------------------ the two halves (S8) and the hidden settled folds (S9)

/** A half of a project's sidebar: "Outcomes" with its own Settled fold, "Discussions" with Working, Waiting, Snoozed, Settled. */
export type Half = "outcomes" | "discussions";

/** The halves' names, as the heads and the move say them. */
export const HALF_NAMES: Readonly<Record<Half, string>> = { outcomes: "Outcomes", discussions: "Discussions" };

/**
 * The halves a sidebar draws, in the member's order (`sidebar_order`, Outcomes on top at first). A list with no
 * outcome to show (Home, a project with none, or one whose only outcomes are settled and hidden) has one half, which
 * folds and has no grip.
 */
export function halvesShown(order: readonly string[] | null | undefined, outcomes: boolean): Half[] {
  if (!outcomes) return ["discussions"];
  const out: Half[] = [];
  for (const h of order ?? []) if ((h === "outcomes" || h === "discussions") && !out.includes(h)) out.push(h);
  for (const h of ["outcomes", "discussions"] as const) if (!out.includes(h)) out.push(h);
  return out;
}

/**
 * A half moved one place (the Up and Down keys on its grip, or a drag past the other head): the new order, and where it
 * landed for the announcement "{name} moved to {n} of {total}". Null when it cannot move that way.
 */
export function moveHalf(order: readonly Half[], half: Half, by: -1 | 1): { order: Half[]; at: number; of: number } | null {
  const at = order.indexOf(half);
  const to = at + by;
  if (at < 0 || to < 0 || to >= order.length) return null;
  const next = [...order];
  next.splice(at, 1);
  next.splice(to, 0, half);
  return { order: next, at: to, of: next.length };
}

/** The words a move is said in, the app's own form. */
export const movedWords = (half: Half, at: number, of: number): string => `${HALF_NAMES[half]} moved to ${at + 1} of ${of}`;

/** A half shows its head alone while it is folded, and both do while a head is lifted to move. */
export const headAlone = (folded: boolean, lifted: boolean): boolean => folded || lifted;

/** What the three switches of Settings, General hide (R17): one "Settled" fold each, off at first. */
export interface HiddenSettled {
  outcomes: boolean;
  threads: boolean;
  discussions: boolean;
}

/** The three switches as the resolved preferences say them (`resolveMemberUiPrefs`, with anything drawn ahead). */
export type SettledPrefs = Pick<MemberUiPrefs, "hideSettledOutcomes" | "hideSettledThreads" | "hideSettledDiscussions">;

/**
 * The three switches: from the resolved preferences when given (the sidebar's, with a change drawn ahead of the hub's
 * answer), else from the member row's `ui_prefs.hide_settled_*`. Only `true` hides; anything else is off.
 */
export function hiddenSettled(member: Row | null | undefined, resolved?: SettledPrefs | null): HiddenSettled {
  if (resolved) return { outcomes: resolved.hideSettledOutcomes === true, threads: resolved.hideSettledThreads === true, discussions: resolved.hideSettledDiscussions === true };
  const wire = member?.ui_prefs;
  const on = (field: string) => !!wire && typeof wire === "object" && !Array.isArray(wire) && (wire as Record<string, unknown>)[field] === true;
  return { outcomes: on("hide_settled_outcomes"), threads: on("hide_settled_threads"), discussions: on("hide_settled_discussions") };
}

/**
 * Whether a project's Outcomes half is drawn: any outcome at all, or a task in none ("Other", `other`), and with
 * settled outcomes hidden only while one is open or kept for later, or "Other" has a task (the heading goes with the
 * Settled fold when nothing else is left).
 */
export function outcomesShown(c: { open: number; later: number; settled: number; other?: number }, hideSettled: boolean): boolean {
  if (c.open > 0 || c.later > 0 || (c.other ?? 0) > 0) return true;
  return c.settled > 0 && !hideSettled;
}

/** Whether a list's "Settled" fold is hidden: a project's Discussions by the Discussions switch, Home's by Threads. */
export const settledFoldHidden = (hidden: HiddenSettled, project: string | null): boolean => (project ? hidden.discussions : hidden.threads);
