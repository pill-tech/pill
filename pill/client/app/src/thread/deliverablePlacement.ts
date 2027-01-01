// Where a thread's deliverable cards stand (DELIVERABLES_UNIFIED_SPEC 9.1, 11.1), as data: tested with no page. A card
// stands in the turn that made or last changed its file, never after every turn: a file made yesterday stays with
// yesterday's turn while today's turns go on under it. A file whose turn is not read in yet (above Show earlier) is
// left out of the flow until that turn comes, and is still a tap away in the thread's More.

import type { DeliverableRecord, ThreadDeliverableRevision } from "../deliverables/types";
import type { Block, StepsPast, Turn } from "./blocks";
import { bareToolId } from "./actionLanguage";
import { t } from "../i18n/t";
import "../i18n/catalogs/en/thread";

type AgTurn = Extract<Turn, { kind: "ag" }>;
type Placeable = Pick<DeliverableRecord, "id" | "name" | "rev" | "revision_count" | "created_at" | "updated_at"> & { thread_revision?: ThreadDeliverableRevision };

/**
 * A file's times and revisions as this thread saw them (`thread_revision`, from `deliverables.list { thread }`): when
 * its live card stands (`live`), when this thread first made or wrote it (`made`), and whether it has an earlier
 * revision of its own to fold (`multiple`). The hub says which revision the card is on (`latest`): this thread's own
 * and a person's edits up to another thread's next, so a person's edit moves it on as it always has, another thread's
 * build or proposal never does, and a turned-down proposal never moved the file. A file this thread first wrote after
 * another made it starts at this thread's first revision, never the file's own making.
 */
export function threadTimes(d: Placeable): { live: number; made: number; multiple: boolean } {
  const tr = d.thread_revision;
  if (!tr) return { live: d.updated_at || d.created_at, made: d.created_at, multiple: d.revision_count > 1 };
  return { live: tr.latest.created_at, made: tr.earliest_at, multiple: tr.count > 1 };
}

/** The revision a file's card is on in this thread (`thread_revision.latest`), else the file's newest. */
export function threadRevisionSeq(d: Pick<Placeable, "revision_count" | "thread_revision">): number {
  return d.thread_revision ? d.thread_revision.latest.seq : d.revision_count;
}

/** One card in a turn: the file's newest card (`live`), or the one-line row its earlier revision leaves (`folded`). */
export interface PlacedDeliverable<D extends Placeable = DeliverableRecord> {
  /** What the turn's list is keyed by: the file and the card's mode, never the record's object. */
  key: string;
  deliverable: D;
  mode: "live" | "folded";
}

export interface DeliverablePlacement<D extends Placeable = DeliverableRecord> {
  /** The cards each agent turn draws after its blocks, by the turn's key, oldest change first. */
  at: ReadonlyMap<string, readonly PlacedDeliverable<D>[]>;
  /** Cards no turn read in can hold (a thread with no agent turn): drawn at the end of the thread, and only then. */
  loose: readonly D[];
  /** Every file of the thread, newest change first: what More lists. */
  all: readonly D[];
}

/** How near a deliverable tool call's time must be to the file's own time to be the call that wrote it. */
export const CALL_SLACK_MS = 5_000;
/** A turn's span, widened: a file is written a moment before the turn's first piece is kept, or after its last. */
export const TURN_LEAD_MS = 1_000;
export const TURN_TAIL_MS = 2_000;

/**
 * The tools that write a deliverable, by tool id (`mcp__pill__deliverable_register`, `deliverable_patch`, a revision
 * committed from its bytes, a working asset promoted, …), AppDrop's publish, whose build the hub keeps as a release
 * deliverable (one revision per build), a forge's pull request snapshot or refresh (NI-W2), which the hub keeps as a
 * pull request deliverable (one revision per change), and `integration_exec`, whose web deploy (Vercel, Cloudflare,
 * Netlify, Railway, Fly.io) the hub keeps as a release deliverable too (NI-W1).
 */
const WRITE_TOOL = /(^|[\s:_.])(deliverable_(register|patch|propose|commit|promote)|integration_appdrop_publish|integration_pr_(snapshot|refresh)|integration_exec)$/;
/** The same calls by the hub's label (`Register a deliverable`, `Edit a deliverable`, `Propose a deliverable edit`,
 * `Commit a deliverable revision`, `Promote a deliverable`, `Published an app with AppDrop`, `Used an integration`), for
 * a call whose node said no tool id. */
const WRITE_LABEL = /\b(register(ed|ing)?|patch(ed|ing)?|edit(ed|ing)?|propos(e|ed|ing)|commit(s|ted|ting)?|promot(e|ed|ing))\b[^\n]*\bdeliverable\b|\bPublished an app with AppDrop\b|\bUsed an integration\b/i;

/** Whether a deliverable is a working asset (a row with no role is a Deliverable). */
export const isWorkingAsset = (d: object): boolean => (d as { role?: unknown }).role === "working_asset";

/**
 * Whether a run's action is a call that wrote a deliverable: the call itself, or a Code Mode script that called one
 * inside it (its `innerTools`, or its trace's calls), so its card stands in that turn as a direct call's does.
 */
export function writesDeliverable(item: { kind: string; toolId?: string; text?: string; innerTools?: readonly string[]; innerCalls?: ReadonlyArray<{ toolId: string }> }): boolean {
  if (item.kind !== "action") return false;
  if (item.innerTools?.some((t) => WRITE_TOOL.test(bareToolId(t))) || item.innerCalls?.some((c) => WRITE_TOOL.test(bareToolId(c.toolId)))) return true;
  if (item.toolId) return WRITE_TOOL.test(bareToolId(item.toolId)) || WRITE_TOOL.test(item.toolId);
  return WRITE_LABEL.test(item.text ?? "");
}

/**
 * How many of an action's deliverable writes have settled: its own, once it returned, and a running script's inner
 * writes as each returns. Counted by the thread to read its files again, so a card a script wrote stands at once. The
 * line of a script's steps past its trace counts them all where the script called a writing tool (`past`).
 */
export function settledWrites(item: { kind: string; state?: string; toolId?: string; text?: string; innerTools?: readonly string[]; innerCalls?: ReadonlyArray<{ toolId: string; ok?: boolean }>; past?: StepsPast }): number {
  if (item.kind === "action" && item.past) return item.past.tools.some((id) => WRITE_TOOL.test(bareToolId(id))) ? item.past.settled : 0;
  if (!writesDeliverable(item)) return 0;
  const inner = item.innerCalls?.filter((c) => c.ok !== undefined && WRITE_TOOL.test(bareToolId(c.toolId))).length ?? 0;
  return inner + (item.state !== "running" ? 1 : 0);
}

/** The deliverable-writing calls of an agent turn: their times. */
function writeCalls(t: AgTurn): { at: number; end: number }[] {
  const out: { at: number; end: number }[] = [];
  for (const b of t.blocks as Block[]) {
    if (b.kind !== "work") continue;
    for (const it of b.items) if (writesDeliverable(it)) out.push({ at: it.at, end: it.end || it.at });
  }
  return out;
}

/** The turn whose call wrote the file at `ts` (pass 1): the nearest such call within CALL_SLACK_MS. */
function byCall(ags: readonly AgTurn[], calls: readonly { at: number; end: number }[][], ts: number): number {
  let best = -1;
  let bestGap = Infinity;
  for (let i = 0; i < ags.length; i++) {
    for (const c of calls[i]!) {
      const gap = ts < c.at ? c.at - ts : ts > c.end ? ts - c.end : 0;
      // Ties to the later turn: a steered turn's later part, or a call written again.
      if (gap <= CALL_SLACK_MS && gap <= bestGap) (best = i), (bestGap = gap);
    }
  }
  return best;
}

/** The latest turn whose span holds `ts` (pass 2). */
function bySpan(ags: readonly AgTurn[], ts: number): number {
  for (let i = ags.length - 1; i >= 0; i--) {
    const t = ags[i]!;
    if (ts >= t.at - TURN_LEAD_MS && ts <= (t.end || t.at) + TURN_TAIL_MS) return i;
  }
  return -1;
}

/** The latest turn begun by `ts`, or the first one (pass 3): a file changed between turns, by the member or later. */
function byOrder(ags: readonly AgTurn[], ts: number): number {
  for (let i = ags.length - 1; i >= 0; i--) if (ags[i]!.at <= ts) return i;
  return 0;
}

/** Where a time lands: an agent turn by its index, `loose` (no agent turn to hold it), or `hidden` (above the window). */
type Spot = number | "loose" | "hidden";

/**
 * Places a thread's files in its turns read in (`turns`, first to last). `hasEarlier`: older turns are not read in
 * yet, so a file older than the first turn read in belongs to one of them and is left out until it comes.
 */
export function placeDeliverables<D extends Placeable>(turns: readonly Turn[], every: readonly D[], opts: { hasEarlier: boolean }): DeliverablePlacement<D> {
  // A working asset (a render's sub-asset, NI-W7) is never a card nor a row of More until it is promoted: the hub leaves
  // it out of the list, and an older answer that still holds one is held to the same rule here.
  const deliverables = every.some(isWorkingAsset) ? every.filter((d) => !isWorkingAsset(d)) : every;
  const ags = turns.filter((t): t is AgTurn => t.kind === "ag");
  const calls = ags.map(writeCalls);
  const first = turns[0];
  const spot = (ts: number, folded: boolean): Spot => {
    // No turn read in at all (a new thread, a seeded one): its files at the end, the only place there is.
    if (!first) return folded ? "hidden" : "loose";
    const inWindow = ts >= first.at - TURN_LEAD_MS;
    if (!inWindow) {
      // Older than every turn read in: its turn is above, not read in yet; never at the end of the thread.
      if (opts.hasEarlier || folded) return "hidden";
      return ags.length ? 0 : "loose";
    }
    if (!ags.length) return folded ? "hidden" : "loose";
    const call = byCall(ags, calls, ts);
    if (call >= 0) return call;
    const span = bySpan(ags, ts);
    if (span >= 0) return span;
    return byOrder(ags, ts);
  };
  const at = new Map<string, PlacedDeliverable<D>[]>();
  const loose: D[] = [];
  const put = (i: number, p: PlacedDeliverable<D>) => {
    const k = ags[i]!.key;
    const list = at.get(k);
    if (list) list.push(p);
    else at.set(k, [p]);
  };
  for (const d of deliverables) {
    const { live: ts, made: madeTs, multiple } = threadTimes(d);
    const live = spot(ts, false);
    if (live === "loose") loose.push(d);
    else if (typeof live === "number") put(live, { key: `${d.id}|live`, deliverable: d, mode: "live" });
    // An earlier revision made in an earlier turn read in: one quiet line there, the live card where it was last changed.
    if (typeof live === "number" && multiple && madeTs && madeTs < ts) {
      const made = spot(madeTs, true);
      if (typeof made === "number" && made < live) put(made, { key: `${d.id}|folded`, deliverable: d, mode: "folded" });
    }
  }
  const older = (a: Placeable, b: Placeable) => threadTimes(a).live - threadTimes(b).live || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
  for (const list of at.values()) list.sort((a, b) => older(a.deliverable, b.deliverable) || (a.mode === b.mode ? 0 : a.mode === "folded" ? -1 : 1));
  loose.sort(older);
  const all = [...deliverables].sort((a, b) => older(b, a));
  return { at, loose, all };
}

/** Whether two threads' views of a file say the same: its newest revision there, and whether another wrote after. */
function sameThreadRevision(a: ThreadDeliverableRevision | undefined, b: ThreadDeliverableRevision | undefined): boolean {
  if (a === b) return true;
  if (!a || !b) return false;
  const x = a.latest;
  const y = b.latest;
  return (
    a.earliest_at === b.earliest_at &&
    a.count === b.count &&
    a.other_thread_later === b.other_thread_later &&
    x.id === y.id &&
    x.seq === y.seq &&
    x.state === y.state &&
    x.created_at === y.created_at &&
    x.summary === y.summary &&
    x.headline === y.headline &&
    x.resolved_at === y.resolved_at &&
    x.superseded_by === y.superseded_by &&
    (x.parents?.length ?? 0) === (y.parents?.length ?? 0) &&
    x.parents?.[0] === y.parents?.[0]
  );
}

/** Whether two records draw the same card: the same file at the same row revision and time, seen the same way. */
const sameRecord = (a: Placeable, b: Placeable) =>
  a === b ||
  (a.id === b.id && a.rev === b.rev && a.updated_at === b.updated_at && a.name === b.name && a.revision_count === b.revision_count && sameThreadRevision(a.thread_revision, b.thread_revision));

function sameRecords<D extends Placeable>(a: readonly D[], b: readonly D[]): boolean {
  return a.length === b.length && a.every((d, i) => sameRecord(d, b[i]!));
}

function samePlaced<D extends Placeable>(a: readonly PlacedDeliverable<D>[], b: readonly PlacedDeliverable<D>[]): boolean {
  return a.length === b.length && a.every((p, i) => p.key === b[i]!.key && sameRecord(p.deliverable, b[i]!.deliverable));
}

/**
 * A thread's file list as read again, kept as the one before when nothing in it changed: a list read every 20s is new
 * objects every time, and a placement worked out again on each would draw every card again.
 */
export function keepRecords<D extends Placeable>(was: readonly D[], next: readonly D[]): readonly D[] {
  return sameRecords(was, next) ? was : next;
}

/**
 * The placement kept where it did not change: each turn's list the same array when it holds the same cards, the lists
 * the same, and the whole placement the one before when nothing moved. A turn's cards are keyed by `key` (the file
 * and its mode), so a card whose file moved on is updated in place, never mounted again.
 */
export function keepPlacement<D extends Placeable>(was: DeliverablePlacement<D> | undefined, next: DeliverablePlacement<D>): DeliverablePlacement<D> {
  if (!was) return next;
  let same = was.at.size === next.at.size;
  const at = new Map<string, readonly PlacedDeliverable<D>[]>();
  for (const [k, list] of next.at) {
    const before = was.at.get(k);
    if (before && samePlaced(before, list)) at.set(k, before);
    else (at.set(k, list), (same = false));
  }
  const loose = sameRecords(was.loose, next.loose) ? was.loose : next.loose;
  const all = sameRecords(was.all, next.all) ? was.all : next.all;
  if (same && loose === was.loose && all === was.all) return was;
  return { at, loose, all };
}

/** What a file's row in More says beside its name: Beside while it is open beside the thread, else its revision. */
export function quickMeta(d: Pick<Placeable, "revision_count" | "thread_revision">, beside: boolean): string {
  if (beside) return t("thread.deliverable.beside");
  const seq = threadRevisionSeq(d);
  return seq > 1 ? t("thread.deliverable.rev", { n: String(seq) }) : "";
}

/** How many files More lists by name; the rest are counted. */
export const QUICK_MOST = 8;
