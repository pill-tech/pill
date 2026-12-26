// What a chip and its hover card say of an entity, past its title, worked
// out in one place from what is known of it: the device's own row (live, so a
// chip follows a task from Queued to In progress to Done as it moves), else
// what the hub said (`entities.resolve`, its extra fields). Pure: the rows it
// reads are passed in, so the chips (`EntityChip`, `entityMarks`, `Sent`) and
// the card (`EntityHover`) draw the same state the same way, and the tests
// read it without a page.

import type { Entity } from "./entityIds";

type Row = Record<string, unknown>;

const s = (v: unknown): string => (typeof v === "string" ? v : "");
const n = (v: unknown): number => (typeof v === "number" && Number.isFinite(v) ? v : 0);

/** Where a task stands: the outcome page's lanes, with the states it ends or is put off in. */
export type TaskStatus = "in_progress" | "queued" | "waiting" | "you" | "stuck" | "later" | "closed" | "dropped";

/** How a state reads: quiet, active (running now), on the member, bad, or ended. */
export type Tone = "muted" | "active" | "attention" | "bad" | "done";

export interface StateLook {
  label: string;
  tone: Tone;
  /** The sprite icon it is drawn with; `null`: the orbiting ring of something running now. */
  icon: string | null;
}

export const TASK_LOOK: Record<TaskStatus, StateLook> = {
  in_progress: { label: "In progress", tone: "active", icon: null },
  queued: { label: "Queued", tone: "muted", icon: "i-clock" },
  waiting: { label: "Waiting", tone: "muted", icon: "i-pause" },
  you: { label: "On you", tone: "attention", icon: "i-ask" },
  stuck: { label: "Stuck", tone: "bad", icon: "i-fault" },
  later: { label: "Later", tone: "muted", icon: "i-clock" },
  closed: { label: "Done", tone: "done", icon: "i-check" },
  dropped: { label: "Dropped", tone: "done", icon: "i-x" },
};

const STATUSES = new Set(Object.keys(TASK_LOOK));

export const isTaskStatus = (v: unknown): v is TaskStatus => typeof v === "string" && STATUSES.has(v);

const openWaits = (i: Row) => ((i.waits_on as Row[] | undefined) ?? []).filter((w) => !w.resolved);
const holderOf = (i: Row) => (i.holder ?? {}) as Row;

/**
 * Where a task stands, from its row: ended or put off first, then as the outcome page's `stand` sorts an open one
 * (stuck, waiting, in progress, on the member, queued). `me`: the member reading; a task held by another member is
 * queued for this one.
 */
export function taskStatus(i: Row, me: string | null): TaskStatus {
  const state = s(i.state);
  if (state === "closed") return "closed";
  if (state === "dropped") return "dropped";
  if (state === "later") return "later";
  if (i.stuck) return "stuck";
  const h = holderOf(i);
  if (openWaits(i).length || ["outside", "system", "time"].includes(s(h.kind))) return "waiting";
  if (i.claim) return "in_progress";
  if (h.kind === "member" && (!me || h.member === me)) return "you";
  return "queued";
}

/** A task's status from what is known: its row on the device first (it is live), else the hub's word for it. */
export function taskStatusOf(row: Row | null | undefined, remote: Entity | null | undefined, me: string | null): TaskStatus | null {
  if (row) return taskStatus(row, me);
  const said = remote?.task_status;
  if (isTaskStatus(said)) return said;
  // An answer from before the hub said a status: its state alone.
  const state = s(remote?.state);
  return state === "closed" || state === "dropped" || state === "later" ? state : null;
}

/** A thread's live state in a word: running, queued, needs you, quiet, or archived. */
export type ThreadLive = "running" | "queued" | "needs" | "quiet" | "archived";

export function threadLive(state: string, needsYou = false): ThreadLive {
  if (state === "running") return "running";
  if (state === "archived") return "archived";
  if (needsYou) return "needs";
  if (state === "queued") return "queued";
  return "quiet";
}

export const THREAD_LOOK: Record<ThreadLive, StateLook> = {
  running: { label: "Running", tone: "active", icon: null },
  queued: { label: "Queued", tone: "muted", icon: "i-clock" },
  needs: { label: "Waiting on you", tone: "attention", icon: "i-ask" },
  quiet: { label: "Idle", tone: "muted", icon: "i-bubble" },
  archived: { label: "Archived", tone: "done", icon: "i-check" },
};

/** What kind of thread it is: a project's discussion, a worker in one of its other roles, or one outside every project. */
export type ThreadKind = "discussion" | "worker" | "thread";

export function threadKindOf(row: Row, role: Row | null | undefined): ThreadKind {
  if (!s(row.project)) return "thread";
  if (role) return role.project_role === "hive" ? "discussion" : "worker";
  if (!s(row.role) || s((row.origin as Row | undefined)?.kind) === "member") return "discussion";
  return "worker";
}

/** A role's name as a person reads it: the record keeps built-in ones lowercase (`hive`). */
export const capName = (name: string): string => (name ? name.charAt(0).toUpperCase() + name.slice(1) : name);

/** What a thread's card calls it: `Discussion`, `Thread`, or `Workhorse thread`. */
export function threadKindLabel(kind: ThreadKind, roleName: string): string {
  if (kind === "discussion") return "Discussion";
  if (kind === "worker") return roleName ? `${capName(roleName)} thread` : "Thread";
  return "Thread";
}

/** When a thread last spoke: its last turn's end, else its last line. */
export const lastAt = (row: Row): number => n((row.last_turn as Row | undefined)?.at) || n(row.last_at);

/**
 * An outcome's tasks by where they stand. `you` and `later` count as waiting here, like the hub's counts. (The outcome
 * page has no Later lane: it sorts a parked task by its holder and claim, so it may show it as Queued.)
 */
export interface OutcomeCounts {
  in_progress: number;
  queued: number;
  waiting: number;
  stuck: number;
  closed: number;
  dropped: number;
}

export const NO_COUNTS: OutcomeCounts = { in_progress: 0, queued: 0, waiting: 0, stuck: 0, closed: 0, dropped: 0 };

/** The counts of the tasks in `outcomes` (an outcome and its parts) among `items`. */
export function outcomeCounts(items: Row[], outcomes: ReadonlySet<string>, me: string | null): OutcomeCounts {
  const c = { ...NO_COUNTS };
  for (const i of items) {
    if (!outcomes.has(s(i.outcome))) continue;
    const st = taskStatus(i, me);
    if (st === "in_progress") c.in_progress++;
    else if (st === "queued") c.queued++;
    else if (st === "waiting" || st === "you" || st === "later") c.waiting++;
    else if (st === "stuck") c.stuck++;
    else if (st === "closed") c.closed++;
    else c.dropped++;
  }
  return c;
}

/** The cells an outcome's card shows: always these five, then Dropped when there are any. Empty: no tasks yet. */
export function countCells(c: OutcomeCounts): Array<{ key: keyof OutcomeCounts; label: string; value: number; strong: boolean }> {
  const total = c.in_progress + c.queued + c.waiting + c.stuck + c.closed + c.dropped;
  if (!total) return [];
  const cells: Array<{ key: keyof OutcomeCounts; label: string; value: number; strong: boolean }> = [
    { key: "in_progress", label: "In progress", value: c.in_progress, strong: false },
    { key: "queued", label: "Queued", value: c.queued, strong: false },
    { key: "waiting", label: "Waiting", value: c.waiting, strong: false },
    { key: "stuck", label: "Stuck", value: c.stuck, strong: c.stuck > 0 },
    { key: "closed", label: "Closed", value: c.closed, strong: false },
  ];
  if (c.dropped) cells.push({ key: "dropped", label: "Dropped", value: c.dropped, strong: false });
  return cells;
}

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

/** How long ago, in words a card reads: `just now`, `4 min ago`, `3 h ago`, `2 d ago`, then the date. */
export function agoWords(at: number | null | undefined, nowMs = Date.now()): string {
  if (!at) return "";
  const ms = Math.max(0, nowMs - at);
  if (ms < MINUTE) return "just now";
  if (ms < HOUR) return `${Math.floor(ms / MINUTE)} min ago`;
  if (ms < DAY) return `${Math.floor(ms / HOUR)} h ago`;
  if (ms < 7 * DAY) return `${Math.floor(ms / DAY)} d ago`;
  return dayWords(at, nowMs);
}

/** A date as a card reads it: `9 Dec`, with the year when it is not this one's. */
export function dayWords(at: number, nowMs = Date.now()): string {
  const d = new Date(at);
  const sameYear = d.getFullYear() === new Date(nowMs).getFullYear();
  return d.toLocaleDateString("en-GB", { day: "numeric", month: "short", ...(sameYear ? {} : { year: "numeric" }) });
}

/** The moment in full, for a time's own title: `9 Dec 2026, 14:32`. */
export function fullTime(at: number): string {
  const d = new Date(at);
  return `${d.toLocaleDateString("en-GB", { day: "numeric", month: "short", year: "numeric" })}, ${d.toLocaleTimeString("en-GB", { hour: "2-digit", minute: "2-digit" })}`;
}

/** Any of the record's ids (a short prefix and a ULID): `prj_`, `itm_`, `rul_`, `bch_`, `sbx_`... */
const ID_IN_WORDS = /\b[a-z]{2,4}_[0-9A-HJKMNP-TV-Z]{26}\b/g;

/**
 * Words for a card, with no raw id left in them: an id a title is known for reads as that title, any other as
 * nothing. Markdown's marks (emphasis, code ticks, headings, list and quote marks, table pipes, a link's address) are
 * dropped, keeping their words; runs of space made one; a mid-dot is never shown.
 */
export function cleanWords(text: string | null | undefined, titleOf: (id: string) => string = () => ""): string {
  if (!text) return "";
  return text
    .replace(ID_IN_WORDS, (id) => titleOf(id))
    .replace(/!?\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/`+/g, "")
    .replace(/(\*\*|__|~~)/g, "")
    // Runs of space made one first, and no `\s*` below starts at every space or newline of a run: a preview of a
    // long padded run stays linear.
    .replace(/[ \t]+/g, " ")
    .replace(/(^|\n)[ \t]*(?:#{1,6}\s+|>\s*|[-*+]\s+|\d+[.)]\s+)/g, "$1")
    // A table's pipes, and its separator row's cells (`|---|:--:|`), the last one cut short too (`|---|---|---`, a
    // preview's end); a cell of dashes before a row's first pipe (`---|---`) as well, and a row with no outer pipes
    // (`--- | ---`, `:--- | ---:`) up to its line's end. Words with dashes (`--flag`, `foo - bar`) are never cells: a
    // cell is dashes and colons alone, up to a pipe, a line's end or the end.
    .replace(/(?<=^|\n|\s)[ \t]*:?-+:?[ \t]*(?=\|)/g, (cell: string, at: number, all: string) => (/\|[ \t]*:?-+:?[ \t]*(?:\||$|\n)/.test(all.slice(at + cell.length)) ? "" : cell))
    .replace(/\|\s*(?::?-+:?[ \t]*(?:\||$|(?=\n))\s*)*/g, " ")
    .replace(/\u00b7/g, " ")
    .replace(/\(\s*\)/g, "")
    .replace(/\s+/g, " ")
    .trim();
}

/** What a chip's words say of its state, for a screen reader: `Fix drag, task, in progress`. */
export function chipLabel(title: string, kindWord: string, state: string | null): string {
  return state ? `${title}, ${kindWord}, ${state.toLowerCase()}` : `${title}, ${kindWord}`;
}

/** What the card calls a project's state. */
export function projectStateLabel(state: string): string {
  return ({ active: "Active", paused: "Paused", stopped: "Stopped", archived: "Archived" } as Record<string, string>)[state] ?? "";
}

/** What the card calls an outcome's state. */
export function outcomeStateLabel(state: string): string {
  return ({ open: "Open", later: "Later", done: "Closed" } as Record<string, string>)[state] ?? "";
}

/** What the card calls an ask's state. */
export function askStateLabel(state: string): string {
  return ({ open: "Waiting on you", answered: "Answered", withdrawn: "Withdrawn" } as Record<string, string>)[state] ?? "";
}

/** What the card calls a notice's state: withdrawn and superseded are dismissed too. One not past says nothing, as on its page. */
export function noticeStateLabel(state: string): string {
  return state === "dismissed" ? "Dismissed" : "";
}

/** What the card calls a routine's state. */
export function routineStateLabel(state: string): string {
  return ({ on: "On", off: "Off", test: "Test", proposed: "Proposed" } as Record<string, string>)[state] ?? "";
}

/** What the card calls a wiki page's freshness: pinned first, then stale or due a review, else its version. */
export function wikiStateLabel(w: { pinned?: boolean | null; stale?: boolean | null; needs_review?: boolean | null; version?: number | null }): string {
  if (w.stale) return "Stale";
  if (w.needs_review) return "Needs review";
  if (w.pinned) return "Pinned";
  return w.version ? `v${w.version}` : "";
}

/** When a routine runs, in words: the one helper the routines' page uses too. */
export { scheduleWords } from "../runs/target";

/** The kind of entity as a card's first line names it. */
export const KIND_LABEL: Record<string, string> = {
  item: "Task",
  task: "Task",
  outcome: "Outcome",
  project: "Project",
  ask: "Ask",
  page: "Deliverable",
  wiki: "Wiki",
  routine: "Routine",
  board_post: "Board",
  notice: "Notice",
  thread: "Thread",
};

/** A chip's state: its key (`data-state`), how it looks, and whether its label is written beside the title. */
export interface ChipState {
  key: string;
  look: StateLook;
  /** A task writes where it stands after its title; a thread only marks that it runs. */
  labelled: boolean;
}

/**
 * The state a chip shows, from its row on the device (live) or the hub's answer: a task's status, a thread running
 * now. Any other kind, or nothing known: none.
 */
export function chipState(kind: string, row: Row | null | undefined, remote: Entity | null | undefined, me: string | null): ChipState | null {
  if (kind === "item" || kind === "task") {
    const st = taskStatusOf(row, remote, me);
    return st ? { key: st, look: TASK_LOOK[st], labelled: true } : null;
  }
  if (kind === "thread") {
    const state = row ? s(row.state) : s(remote?.state);
    return state === "running" ? { key: "running", look: THREAD_LOOK.running, labelled: false } : null;
  }
  return null;
}
